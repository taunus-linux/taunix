//! tdtd: Taunus debug daemon. Started by taunus-shell only while developer mode is on, as the
//! session user. Listens on the USB link (172.16.42.1) and serves tdt: shell, exec, screenshots,
//! touch input, remote control, file transfer. Unknown hosts are authorised by a popup on the
//! device (taunus-shell).
//!
//! `tdtd --root` is the second instance for rooted debugging (OpenRC service tdtd-root, started and
//! stopped by taunus-authd): same protocol on ROOT_PORT, but it never asks anyone and reads nothing
//! the session user can write. It serves only the computers in the authorization taunus-authd wrote
//! (/run/taunus-rootdebug: `expires`, `key` lines, root's file), until it runs out. Release builds:
//! only over USB (bound to usb0, never a connection from the device itself). Debug builds (feature
//! `debug-build`): every network. No screenshots, touch input or remote control in this mode.
mod auth;
mod lock;
mod net;
mod process;
mod serve;
mod transfer;

use std::fs;
use std::io;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use tdt::keys;
use tdt::proto::{self, write_frame, Kind};

use crate::net::listen;
use crate::serve::serve;

pub(crate) type Out = Arc<Mutex<TcpStream>>;

pub(crate) fn send(out: &Out, kind: Kind, payload: &[u8]) -> io::Result<()> {
    write_frame(&mut *out.lock().unwrap(), kind, payload)
}

pub(crate) static CONFIG: OnceLock<PathBuf> = OnceLock::new();
static ROOT: AtomicBool = AtomicBool::new(false);
pub(crate) static AUTH: OnceLock<PathBuf> = OnceLock::new();
/// Built with BUILD_TYPE=debug: the root daemon listens on every network.
pub(crate) const DEBUG_BUILD: bool = cfg!(feature = "debug-build");
/// Printed at the start: `cargo xtask check` finds the build type in the binary.
const BUILD_MARK: &str =
    if DEBUG_BUILD { "taunus-build-type=debug" } else { "taunus-build-type=release" };
/// The USB network (taunus-usb): the only way in for the root daemon of a release build.
const USB_IFACE: &str = "usb0";

pub(crate) fn config_dir() -> PathBuf {
    CONFIG.get().cloned().unwrap_or_else(|| keys::config_dir("taunus"))
}

pub(crate) fn root_mode() -> bool {
    ROOT.load(Ordering::Relaxed)
}

pub(crate) fn role() -> u8 {
    if root_mode() {
        proto::ROLE_ROOT
    } else {
        proto::ROLE_USER
    }
}

/// This daemon's own key (the computer pins it): the root daemon's out of the session user's reach.
pub(crate) static DEVICE_KEY: OnceLock<ed25519_dalek::SigningKey> = OnceLock::new();

fn device_key_file() -> PathBuf {
    match (root_mode(), CONFIG.get()) {
        (true, Some(c)) => c.join("tdtd-root-key"),
        (true, None) => "/data/keys/tdtd-root/key".into(),
        (false, _) => config_dir().join("tdtd-key"),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut bind = std::env::var("TDTD_BIND").ok();
    let mut config = std::env::var_os("TDTD_CONFIG").map(PathBuf::from);
    let mut auth = std::env::var_os("TDTD_AUTH").map(PathBuf::from);
    let mut iface = None;
    let mut service = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => ROOT.store(true, Ordering::Relaxed),
            "--service" => service = true,
            "--bind" => bind = args.next(),
            "--config" => config = args.next().map(PathBuf::from),
            "--auth" => auth = args.next().map(PathBuf::from),
            "--iface" => iface = args.next(),
            other => {
                eprintln!(
                    "tdtd: unknown argument `{other}`\nusage: tdtd [--root [--auth file] \
             [--iface name]] [--service] [--bind addr:port] [--config dir]"
                );
                std::process::exit(2);
            }
        }
    }
    if let Some(c) = config {
        let _ = CONFIG.set(c);
    }
    if let Some(a) = auth {
        let _ = AUTH.set(a);
    }
    match keys::key_file(&device_key_file()) {
        Ok(k) => {
            let _ = DEVICE_KEY.set(k);
        }
        Err(e) => {
            eprintln!("tdtd: {}: {e}", device_key_file().display());
            std::process::exit(1);
        }
    }
    let port = if root_mode() { proto::ROOT_PORT } else { proto::PORT };
    // the root daemon of a debug build: USB and Wi-Fi
    let bind = bind.unwrap_or_else(|| {
        if root_mode() && DEBUG_BUILD {
            format!("0.0.0.0:{port}")
        } else {
            format!("172.16.42.1:{port}")
        }
    });
    // release root daemon: only connections through the USB interface, none from the device itself
    // (a listener on loopback, only ever the tests', is reachable from the device only anyway)
    let loopback = bind.parse::<std::net::SocketAddr>().is_ok_and(|a| a.ip().is_loopback());
    let usb_only = root_mode() && !DEBUG_BUILD && !loopback;
    // no root daemon (debug builds too) takes connections from programs on the device itself
    let refuse_local = root_mode() && !loopback;
    let iface = if usb_only {
        Some(iface.unwrap_or_else(|| {
            fs::read_to_string("/run/taunus-usb.if")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| USB_IFACE.into())
        }))
    } else {
        None
    };
    if !root_mode() && !service {
        // die with taunus-shell: developer mode is the shell's to switch (OpenRC services stay up
        // on their own)
        unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
    }
    eprintln!(
        "tdtd {}{} starting on {bind}{} ({})",
        env!("CARGO_PKG_VERSION"),
        if root_mode() { " (root)" } else { "" },
        iface.as_deref().map(|i| format!(" ({i} only)")).unwrap_or_default(),
        std::hint::black_box(BUILD_MARK)
    );
    // the USB network may come up after us
    let listener = loop {
        match listen(&bind, iface.as_deref()) {
            Ok(l) => break l,
            Err(e) => {
                eprintln!("tdtd: bind {bind}: {e}; retrying");
                thread::sleep(Duration::from_secs(2));
            }
        }
    };
    for conn in listener.incoming().flatten() {
        let _ = conn.set_nodelay(true);
        thread::spawn(move || {
            if let Err(e) = serve(conn, refuse_local) {
                if e.kind() != io::ErrorKind::UnexpectedEof {
                    eprintln!("tdtd: connection: {e}");
                }
            }
        });
    }
}
