//! What follows an answer: tdtd --root, the restart, and the passcode window.
use super::config::Conf;
use super::requests::{handle, Act, Peer};
use ed25519_dalek::SigningKey;
use std::io::Write;
use std::os::unix::net::UnixStream;
use taunus_core::attest;
use taunus_keyd::guard::{Guard, Refusal};
use taunus_keyd::window::{Closed, Window};

/// tdtd --root (OpenRC service tdtd-root, not in any runlevel). False when it failed.
pub(super) fn root_service(act: &Act) -> bool {
    let verb = match act {
        Act::None | Act::Open(_) | Act::State | Act::Close | Act::Key(_) => return true,
        Act::Start => "start",
        Act::Stop => "stop",
        Act::Reboot => {
            unsafe { libc::sync() };
            if let Err(e) = std::process::Command::new("/sbin/reboot").status() {
                eprintln!("taunus-authd: reboot: {e}");
            }
            return true;
        }
    };
    match std::process::Command::new("/sbin/rc-service")
        .args(["tdtd-root", verb])
        .stdin(std::process::Stdio::null())
        .status()
    {
        Ok(s) if s.success() => true,
        Ok(s) => {
            eprintln!("taunus-authd: tdtd-root {verb}: {s}");
            false
        }
        Err(e) => {
            eprintln!("taunus-authd: tdtd-root {verb}: {e}");
            false
        }
    }
}

/// The window sent a line, or closed the line (it is over).
pub(super) fn serve_window(c: &Conf, g: &Guard, key: &SigningKey, win: &mut Option<Window>) {
    let Some(w) = win.as_mut() else { return };
    let Some(line) = w.line() else { return close_window(c, win) };
    let (reply, act) = match handle(c, g, key, Peer::Window, 0, &line, attest::now()) {
        Ok(r) => r,
        Err(Refusal::Other(e)) => {
            eprintln!("taunus-authd: window: refused: {e}");
            (Refusal::Other(e).reply(), Act::None)
        }
        Err(r) => (r.reply(), Act::None),
    };
    w.reply(&reply);
    root_service(&act);
}

pub(super) fn close_window(c: &Conf, win: &mut Option<Window>) {
    if let Some(w) = win.take() {
        if w.close() == Closed::Changed {
            // the shell forgets what it knew of the passcode, and tells a phone that asked
            let told = UnixStream::connect(&c.shell_socket)
                .and_then(|mut s| s.write_all(b"passcode-changed"));
            if let Err(e) = told {
                eprintln!("taunus-authd: telling the shell: {e}");
            }
        }
    }
}

pub(super) fn open_window(c: &Conf, g: &Guard, win: &mut Option<Window>, kind: &str) -> String {
    if win.is_some() {
        return "busy".into();
    }
    // the kinds match what there is: the first passcode is set, a set one changed or removed
    if (kind == "on") == g.has_passcode() {
        return "refused".into();
    }
    let profile = taunus_device::get().ok();
    let touch = profile.and_then(|p| p.touch.as_ref()).map(|t| t.name.as_str());
    // taunus-hwd keeps these
    let hwd: Vec<&str> = profile
        .map(|p| p.keys.device.iter().chain(p.keys.ignore.iter()).map(String::as_str).collect())
        .unwrap_or_default();
    match Window::open(&c.window, kind, touch, &hwd) {
        Ok(w) => {
            eprintln!("taunus-authd: passcode window open ({kind})");
            *win = Some(w);
            "ok".into()
        }
        Err(e) => {
            eprintln!("taunus-authd: passcode window: {e}");
            "refused".into()
        }
    }
}
