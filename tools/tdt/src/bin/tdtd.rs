//! tdtd: Taunus debug daemon. Started by taunus-shell only while developer mode is on, as the
//! session user. Listens on the USB link (172.16.42.1) and serves tdt: shell, exec, screenshots,
//! touch input, remote control, file transfer. Unknown hosts are authorised by a popup on the device (taunus-shell).
//!
//! `tdtd --root` is the second instance for rooted debugging (OpenRC service tdtd-root, started and stopped by
//! taunus-authd): same protocol on ROOT_PORT, but it never asks anyone and reads nothing the session user can
//! write. It serves only the computers in the authorization taunus-authd wrote (/run/taunus-rootdebug: `expires`,
//! `key` lines, root's file), until it runs out. Release builds: only over USB (bound to usb0, never a connection
//! from the device itself). Debug builds (feature `debug-build`): every network. No screenshots, touch input or
//! remote control in this mode.
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use tdt::keys::{self, fingerprint, hex};
use tdt::proto::{self, read_frame, write_frame, Kind};
use tdt::{inject, seq};

type Out = Arc<Mutex<TcpStream>>;

fn send(out: &Out, kind: Kind, payload: &[u8]) -> io::Result<()> {
    write_frame(&mut *out.lock().unwrap(), kind, payload)
}

static CONFIG: OnceLock<PathBuf> = OnceLock::new();
static ROOT: AtomicBool = AtomicBool::new(false);
static AUTH: OnceLock<PathBuf> = OnceLock::new();
/// Built with BUILD_TYPE=debug: the root daemon listens on every network.
const DEBUG_BUILD: bool = cfg!(feature = "debug-build");
/// Printed at the start: `cargo xtask check` finds the build type in the binary.
const BUILD_MARK: &str =
    if DEBUG_BUILD { "taunus-build-type=debug" } else { "taunus-build-type=release" };
const AUTH_FILE: &str = "/run/taunus-rootdebug";
/// The session user (whose shell knows whether the device is locked).
const SESSION_USER: &str = "pad";
/// The USB network (taunus-usb): the only way in for the root daemon of a release build.
const USB_IFACE: &str = "usb0";

fn config_dir() -> PathBuf {
    CONFIG.get().cloned().unwrap_or_else(|| keys::config_dir("taunus"))
}

fn root_mode() -> bool {
    ROOT.load(Ordering::Relaxed)
}

fn role() -> u8 {
    if root_mode() {
        proto::ROLE_ROOT
    } else {
        proto::ROLE_USER
    }
}

/// This daemon's own key (the computer pins it): the root daemon's out of the session user's reach.
static DEVICE_KEY: OnceLock<ed25519_dalek::SigningKey> = OnceLock::new();

fn device_key_file() -> PathBuf {
    match (root_mode(), CONFIG.get()) {
        (true, Some(c)) => c.join("tdtd-root-key"),
        (true, None) => "/data/keys/tdtd-root/key".into(),
        (false, _) => config_dir().join("tdtd-key"),
    }
}

/// The root daemon's authorization (written by taunus-authd): expiry (0 = never) and the allowed keys. Only a file
/// of root (or of this daemon's own user, for the tests) that nobody else may write counts.
fn root_auth(path: &std::path::Path) -> Option<(u64, Vec<String>)> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path).ok()?;
    if (m.uid() != 0 && m.uid() != unsafe { libc::geteuid() })
        || m.mode() & 0o022 != 0
        || !m.is_file()
    {
        eprintln!("tdtd: {} is not root's own file, ignored", path.display());
        return None;
    }
    parse_auth(&fs::read_to_string(path).ok()?)
}

fn parse_auth(s: &str) -> Option<(u64, Vec<String>)> {
    let mut expires = None;
    let mut keys = Vec::new();
    for l in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match l.split_once(' ') {
            Some(("expires", v)) => expires = Some(v.trim().parse().ok()?),
            Some(("key", k))
                if k.len() == 64
                    && k.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) =>
            {
                keys.push(k.to_string())
            }
            _ => return None,
        }
    }
    Some((expires?, keys))
}

/// Seconds since boot: the clock taunus-authd stamps the expiry with (the wall clock can be stepped back).
fn now() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) };
    t.tv_sec.max(0) as u64
}

/// Why the root daemon refuses this key, if it does.
fn root_refusal(auth: Option<(u64, Vec<String>)>, key: &str, now: u64) -> Option<&'static str> {
    let Some((expires, keys)) = auth else { return Some("rooted debugging is off on the device") };
    if expires != 0 && now >= expires {
        return Some("rooted debugging has run out: turn it on again on the device");
    }
    if !keys.iter().any(|k| k == key) {
        return Some("this computer is not the one chosen for rooted debugging on the device (Settings > Developer)");
    }
    None
}

/// Is `ip` one of this device's own addresses (a connection from a program here, not over the cable)?
fn local_address(ip: std::net::IpAddr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    let ip = match ip {
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => std::net::IpAddr::V4(v4),
            None => std::net::IpAddr::V6(v6),
        },
        v4 => v4,
    };
    let mut found = false;
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return true; // cannot tell: refuse
        }
        let mut p = list;
        while !p.is_null() {
            let a = (*p).ifa_addr;
            if !a.is_null() {
                let mine = match (*a).sa_family as i32 {
                    libc::AF_INET => {
                        let sin = &*(a as *const libc::sockaddr_in);
                        Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(
                            sin.sin_addr.s_addr,
                        ))))
                    }
                    libc::AF_INET6 => {
                        let sin6 = &*(a as *const libc::sockaddr_in6);
                        Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
                    }
                    _ => None,
                };
                found |= mine == Some(ip);
            }
            p = (*p).ifa_next;
        }
        libc::freeifaddrs(list);
    }
    found
}

/// Listen on `bind`, and with `iface` only for connections that come in through that interface.
fn listen(bind: &str, iface: Option<&str>) -> io::Result<TcpListener> {
    let Some(iface) = iface else { return TcpListener::bind(bind) };
    let addr: std::net::SocketAddrV4 = bind
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bind: an IPv4 address:port"))?;
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let l = TcpListener::from_raw_fd(fd);
        let one: libc::c_int = 1;
        let len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            &one as *const _ as *const libc::c_void,
            len,
        );
        if libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            iface.as_ptr() as *const libc::c_void,
            iface.len() as libc::socklen_t,
        ) != 0
        {
            return Err(io::Error::other(format!("{iface}: {}", io::Error::last_os_error())));
        }
        let sa = libc::sockaddr_in {
            sin_family: libc::AF_INET as libc::sa_family_t,
            sin_port: addr.port().to_be(),
            sin_addr: libc::in_addr { s_addr: u32::from(*addr.ip()).to_be() },
            sin_zero: [0; 8],
        };
        if libc::bind(
            fd,
            &sa as *const _ as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        if libc::listen(fd, 64) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(l)
    }
}

fn authorized() -> HashMap<String, String> {
    let mut m = HashMap::new();
    if let Ok(s) = fs::read_to_string(config_dir().join("tdt-authorized")) {
        for l in s.lines() {
            let (k, name) = l.split_once(' ').unwrap_or((l, ""));
            m.insert(k.to_string(), name.trim().to_string());
        }
    }
    m
}

/// The lock state in the shell's `state` reply (`lock locked|unlocked`).
fn lock_state(reply: &str) -> Option<bool> {
    reply.lines().find_map(|l| match l.strip_prefix("lock ")?.trim() {
        "locked" => Some(true),
        "unlocked" => Some(false),
        _ => None,
    })
}

/// The shell's control socket: in our runtime dir (user daemon; the tests' root daemon), or the session user's
/// (the root daemon as a service has none).
fn shell_socket() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Some(PathBuf::from(d).join("taunus-shell.sock"));
    }
    if !root_mode() {
        return None;
    }
    let name = std::ffi::CString::new(SESSION_USER).ok()?;
    let pw = unsafe { libc::getpwnam(name.as_ptr()) };
    if pw.is_null() {
        return None;
    }
    Some(PathBuf::from(format!("/run/user/{}/taunus-shell.sock", unsafe { (*pw).pw_uid })))
}

/// Is the device locked? Asks the shell (its control socket); None when it cannot tell.
fn device_locked() -> Option<bool> {
    let p = shell_socket()?;
    let mut s = UnixStream::connect(p).ok()?;
    s.write_all(b"state").ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    lock_state(&out)
}

/// Ask the shell to show the "Allow this computer?" popup; its answer lands in
/// `tdt-auth/<key>` ("allow" or "deny"). Waits up to 60 s.
fn ask_user(public: &[u8; 32], peer: &str) -> bool {
    let dir = config_dir().join("tdt-auth");
    let _ = fs::create_dir_all(&dir);
    let key = hex(public);
    let answer = dir.join(&key);
    let _ = fs::remove_file(&answer);
    let sock = std::env::var("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("taunus-shell.sock"));
    let sent = sock
        .ok()
        .and_then(|p| UnixStream::connect(p).ok())
        .and_then(|mut s| s.write_all(format!("tdtauth {} {}", key, peer).as_bytes()).ok());
    if sent.is_none() {
        return false;
    }
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(60) {
        if let Ok(a) = fs::read_to_string(&answer) {
            let _ = fs::remove_file(&answer);
            return a.trim() == "allow";
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

fn handshake(stream: &mut TcpStream, out: &Out) -> io::Result<bool> {
    let key = DEVICE_KEY.get().expect("device key");
    let device = key.verifying_key().to_bytes();
    let nonce = keys::random_bytes::<32>()?;
    send(out, Kind::Hello, &[&[proto::VERSION, role()][..], &device, &nonce].concat())?;
    let (kind, p) = read_frame(stream)?;
    if kind != Kind::Auth || p.len() != 128 {
        send(out, Kind::Deny, b"bad auth frame (update tdt on the computer)")?;
        return Ok(false);
    }
    let public: [u8; 32] = p[..32].try_into().unwrap();
    let client_nonce: [u8; 32] = p[32..64].try_into().unwrap();
    let sig: [u8; 64] = p[64..].try_into().unwrap();
    if !keys::verify(&public, &keys::client_message(role(), &device, &nonce, &client_nonce), &sig) {
        send(out, Kind::Deny, b"bad signature")?;
        return Ok(false);
    }
    send(
        out,
        Kind::Proof,
        &keys::sign(key, &keys::device_message(role(), &public, &nonce, &client_nonce)),
    )?;
    if root_mode() {
        // only what taunus-authd decided; nothing the session user can write
        let auth =
            root_auth(AUTH.get().map(PathBuf::as_path).unwrap_or(std::path::Path::new(AUTH_FILE)));
        if let Some(why) = root_refusal(auth, &hex(&public), now()) {
            send(out, Kind::Deny, why.as_bytes())?;
            return Ok(false);
        }
        send(out, Kind::Ok, b"")?;
        return Ok(true);
    }
    if authorized().contains_key(&hex(&public)) {
        send(out, Kind::Ok, b"")?;
        return Ok(true);
    }
    send(out, Kind::Wait, fingerprint(&public).as_bytes())?;
    let peer = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    if ask_user(&public, &peer) {
        send(out, Kind::Ok, b"")?;
        Ok(true)
    } else {
        send(out, Kind::Deny, b"denied on the device")?;
        Ok(false)
    }
}

/// The computer that connected last (`$XDG_RUNTIME_DIR/tdt-peer`): debug builds of taunus-accountsd look for an
/// Ollama server there.
fn note_peer(stream: &TcpStream) {
    if let (Some(d), Ok(a)) = (std::env::var_os("XDG_RUNTIME_DIR"), stream.peer_addr()) {
        if !local_address(a.ip()) {
            let _ = fs::write(PathBuf::from(d).join("tdt-peer"), format!("{}\n", a.ip()));
        }
    }
}

fn serve(mut stream: TcpStream, refuse_local: bool) -> io::Result<()> {
    let out: Out = Arc::new(Mutex::new(stream.try_clone()?));
    if refuse_local && stream.peer_addr().map(|a| local_address(a.ip())).unwrap_or(true) {
        // a program on the device itself: never root
        eprintln!("tdtd: root connection from this device refused");
        send(
            &out,
            Kind::Deny,
            b"rooted debugging is only for a computer, not for programs on the device",
        )?;
        return Ok(());
    }
    stream.set_read_timeout(Some(Duration::from_secs(90)))?;
    if !handshake(&mut stream, &out)? {
        return Ok(());
    }
    if !root_mode() {
        note_peer(&stream);
    }
    stream.set_read_timeout(None)?;
    let (kind, req) = read_frame(&mut stream)?;
    if kind != Kind::Req {
        return Ok(());
    }
    let req = String::from_utf8_lossy(&req).into_owned();
    let (head, body) = req.split_once('\n').unwrap_or((&req, ""));
    let (verb, args) = head.split_once(' ').unwrap_or((head, ""));
    if root_mode() && matches!(verb, "screenshot" | "input" | "type" | "control" | "layout") {
        return fail(&out, &format!("`{verb}` is not available over the root connection"));
    }
    // release builds: nothing but the device's info while it is locked, root daemon too (debug builds: as before)
    if !DEBUG_BUILD && verb != "info" {
        match device_locked() {
            Some(false) => {}
            Some(true) => return fail(&out, "the device is locked: unlock it and try again"),
            None => return fail(&out, "cannot tell whether the device is locked (taunus-shell not running?): unlock it and try again"),
        }
    }
    match verb {
        "info" => {
            let up = fs::read_to_string("/proc/uptime").unwrap_or_default();
            let info = format!(
                "tdtd {} protocol {}{}\nuptime {}\n",
                env!("CARGO_PKG_VERSION"),
                proto::VERSION,
                if root_mode() { " root" } else { "" },
                up.split(' ').next().unwrap_or("?")
            );
            // release builds: tell why nothing else works now
            let info = if !DEBUG_BUILD && !root_mode() && device_locked() == Some(true) {
                info + "locked: unlock the device\n"
            } else {
                info
            };
            send(&out, Kind::Data, info.as_bytes())?;
            send(&out, Kind::Exit, &proto::exit_payload(0))
        }
        "screenshot" => match Command::new("grim").arg("-").stderr(Stdio::piped()).output() {
            Ok(o) if o.status.success() => {
                send(&out, Kind::Data, &o.stdout)?;
                send(&out, Kind::Exit, &proto::exit_payload(0))
            }
            Ok(o) => {
                send(&out, Kind::Err, &o.stderr)?;
                send(&out, Kind::Exit, &proto::exit_payload(1))
            }
            Err(e) => {
                send(&out, Kind::Err, format!("grim: {e}\n").as_bytes())?;
                send(&out, Kind::Exit, &proto::exit_payload(1))
            }
        },
        "input" => {
            let result = seq::parse(body).and_then(|s| inject::run(&s));
            match result {
                Ok(()) => send(&out, Kind::Exit, &proto::exit_payload(0)),
                Err(e) => {
                    send(&out, Kind::Err, format!("{e}\n").as_bytes())?;
                    send(&out, Kind::Exit, &proto::exit_payload(1))
                }
            }
        }
        // the body is the text, exactly; it may be a secret: never logged
        "type" => match tdt::typing::run(body, args.split_whitespace().any(|a| a == "enter")) {
            Ok(()) => send(&out, Kind::Exit, &proto::exit_payload(0)),
            Err(e) => fail(&out, &e),
        },
        "control" => tdt::control::serve::run(stream, out),
        "layout" => match tdt::layout::collect(args.trim()) {
            Ok(text) => {
                send(&out, Kind::Data, text.as_bytes())?;
                send(&out, Kind::Exit, &proto::exit_payload(0))
            }
            Err(e) => fail(&out, &e),
        },
        "reboot" | "shutdown" => {
            let recovery = verb == "reboot" && matches!(args.trim(), "recovery" | "--recovery");
            // answer first: the connection would not survive the command
            finish(&out, 0)?;
            std::thread::sleep(Duration::from_millis(300));
            // root directly, the session user through taunus-hwd
            let cmd =
                if verb == "reboot" { "/usr/local/bin/reboot" } else { "/usr/local/bin/poweroff" };
            let mut c = Command::new(cmd);
            if recovery {
                c.arg("recovery");
            }
            let _ = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            Ok(())
        }
        "push" => push(stream, out, body),
        "pull" => pull(out, body),
        "exec" => exec(stream, out, args),
        "shell" => pty_shell(stream, out, args),
        _ => {
            send(&out, Kind::Err, format!("unknown request `{verb}`\n").as_bytes())?;
            send(&out, Kind::Exit, &proto::exit_payload(1))
        }
    }
}

fn fail(out: &Out, msg: &str) -> io::Result<()> {
    send(out, Kind::Err, format!("{msg}\n").as_bytes())?;
    send(out, Kind::Exit, &proto::exit_payload(1))
}

fn finish(out: &Out, code: i32) -> io::Result<()> {
    send(out, Kind::Exit, &proto::exit_payload(code))?;
    let _ = out.lock().unwrap().shutdown(std::net::Shutdown::Both);
    Ok(())
}

/// Where a pushed item lands: `dest` itself, or `dest/<name>` when dest is a directory or ends in `/`.
fn push_target(dest: &str, name: &str) -> PathBuf {
    let name = std::path::Path::new(name).file_name().map(PathBuf::from).unwrap_or_default();
    let is_dir = dest.ends_with('/') || fs::metadata(dest).map(|m| m.is_dir()).unwrap_or(false);
    if is_dir && !name.as_os_str().is_empty() {
        PathBuf::from(dest).join(name)
    } else {
        PathBuf::from(dest)
    }
}

/// `push` (body `<dest>\n<mode|tar>\n<name>`): receive Stdin frames until Eof. A file is written next to its
/// target as `.tdt-part` and renamed, so a broken transfer never leaves half a file in place.
fn push(mut stream: TcpStream, out: Out, body: &str) -> io::Result<()> {
    let mut lines = body.split('\n');
    let dest = lines.next().unwrap_or("");
    let mode = lines.next().unwrap_or("644");
    let name = lines.next().unwrap_or("");
    if dest.is_empty() {
        return fail(&out, "push: no destination");
    }
    let target = push_target(dest, name);
    let mut error: Option<String> = None;
    if mode == "tar" {
        let made = fs::create_dir_all(&target);
        let child = made.map_err(|e| format!("{}: {e}", target.display())).and_then(|_| {
            Command::new("tar")
                .args(["-x", "-o", "-C"])
                .arg(&target)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("tar: {e}"))
        });
        let mut child = match child {
            Ok(c) => Some(c),
            Err(e) => {
                error = Some(e);
                None
            }
        };
        let mut stdin = child.as_mut().and_then(|c| c.stdin.take());
        while let Ok((kind, p)) = read_frame(&mut stream) {
            match kind {
                Kind::Stdin => {
                    if let Some(s) = stdin.as_mut() {
                        if s.write_all(&p).is_err() {
                            stdin = None;
                        }
                    }
                }
                Kind::Eof => break,
                _ => {}
            }
        }
        drop(stdin);
        if let Some(c) = child {
            match c.wait_with_output() {
                Ok(o) if o.status.success() => {}
                Ok(o) => {
                    error = Some(format!("tar: {}", String::from_utf8_lossy(&o.stderr).trim()))
                }
                Err(e) => error = Some(format!("tar: {e}")),
            }
        }
    } else {
        if dest.ends_with('/') {
            let _ = fs::create_dir_all(dest);
        }
        let part = PathBuf::from(format!("{}.tdt-part", target.display()));
        let mut file = match fs::File::create(&part) {
            Ok(f) => Some(f),
            Err(e) => {
                error = Some(format!("{}: {e}", target.display()));
                None
            }
        };
        while let Ok((kind, p)) = read_frame(&mut stream) {
            match kind {
                Kind::Stdin => {
                    if let Some(f) = file.as_mut() {
                        if let Err(e) = f.write_all(&p) {
                            error = Some(format!("{}: {e}", target.display()));
                            file = None;
                        }
                    }
                }
                Kind::Eof => {
                    if file.is_some() && error.is_none() {
                        use std::os::unix::fs::PermissionsExt;
                        let bits = u32::from_str_radix(mode, 8).unwrap_or(0o644) & 0o7777;
                        let done = fs::set_permissions(&part, fs::Permissions::from_mode(bits))
                            .and_then(|_| fs::rename(&part, &target));
                        if let Err(e) = done {
                            error = Some(format!("{}: {e}", target.display()));
                        }
                    }
                    break;
                }
                _ => {}
            }
        }
        if error.is_some() || file.is_none() {
            let _ = fs::remove_file(&part);
        }
    }
    match error {
        Some(e) => {
            send(&out, Kind::Err, format!("{e}\n").as_bytes())?;
            finish(&out, 1)
        }
        None => finish(&out, 0),
    }
}

/// `pull` (body `<path>`): header frame, then the file bytes or a tar archive of the directory.
fn pull(out: Out, body: &str) -> io::Result<()> {
    let path = body.trim_end_matches('\n');
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return fail(&out, &format!("{path}: {e}")),
    };
    if meta.is_dir() {
        send(&out, Kind::Data, b"tar\n")?;
        let mut child = match Command::new("tar")
            .args(["-c", "-C", path, "."])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => return fail(&out, &format!("tar: {e}")),
        };
        let mut stdout = child.stdout.take().unwrap();
        let mut buf = vec![0u8; 65536];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 || send(&out, Kind::Data, &buf[..n]).is_err() {
                break;
            }
        }
        let o = child.wait_with_output()?;
        if !o.status.success() {
            send(&out, Kind::Err, &o.stderr)?;
        }
        return finish(&out, if o.status.success() { 0 } else { 1 });
    }
    use std::os::unix::fs::PermissionsExt;
    let mut file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return fail(&out, &format!("{path}: {e}")),
    };
    send(
        &out,
        Kind::Data,
        format!("file {:o} {}\n", meta.permissions().mode() & 0o7777, meta.len()).as_bytes(),
    )?;
    let mut buf = vec![0u8; 65536];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => send(&out, Kind::Data, &buf[..n])?,
            Err(e) => return fail(&out, &format!("{path}: {e}")),
        }
    }
    finish(&out, 0)
}

/// `exec <command line>`: sh -c, no terminal; stdin/stdout/stderr are streamed.
fn exec(mut stream: TcpStream, out: Out, cmdline: &str) -> io::Result<()> {
    let mut child = Command::new("/bin/sh")
        .args(["-c", cmdline])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pump = |mut r: Box<dyn Read + Send>, kind: Kind, out: Out| {
        thread::spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 || send(&out, kind, &buf[..n]).is_err() {
                    break;
                }
            }
        })
    };
    let t1 = pump(Box::new(child.stdout.take().unwrap()), Kind::Data, out.clone());
    let t2 = pump(Box::new(child.stderr.take().unwrap()), Kind::Err, out.clone());
    let mut stdin = child.stdin.take();
    let waiter = {
        let out = out.clone();
        thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            let _ = t1.join();
            let _ = t2.join();
            let _ = send(&out, Kind::Exit, &proto::exit_payload(code));
            let _ = out.lock().unwrap().shutdown(std::net::Shutdown::Both);
        })
    };
    while let Ok((kind, p)) = read_frame(&mut stream) {
        match kind {
            Kind::Stdin => {
                if let Some(s) = stdin.as_mut() {
                    let _ = s.write_all(&p);
                }
            }
            Kind::Eof => stdin = None,
            _ => {}
        }
    }
    drop(stdin);
    let _ = waiter.join();
    Ok(())
}

fn set_winsize(fd: i32, cols: u16, rows: u16) {
    let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) };
}

/// `shell <cols> <rows> <TERM>`: login shell on a pseudo terminal.
fn pty_shell(mut stream: TcpStream, out: Out, args: &str) -> io::Result<()> {
    let mut a = args.split_whitespace();
    let cols: u16 = a.next().and_then(|v| v.parse().ok()).unwrap_or(80);
    let rows: u16 = a.next().and_then(|v| v.parse().ok()).unwrap_or(24);
    let term = a.next().unwrap_or("xterm-256color").to_string();

    let (mut m, mut s) = (-1, -1);
    let ws = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
    if unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), &ws) } != 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(s, libc::F_SETFD, libc::FD_CLOEXEC);
    }
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(m), OwnedFd::from_raw_fd(s)) };
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-l").env("TERM", term);
    cmd.stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            libc::ioctl(0, libc::TIOCSCTTY as _, 0);
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    drop(cmd);
    let mut reader = fs::File::from(master.try_clone()?);
    let mut writer = fs::File::from(master.try_clone()?);
    let master_fd = std::os::fd::AsRawFd::as_raw_fd(&master);

    let pump_out = out.clone();
    let pump = thread::spawn(move || {
        let mut buf = [0u8; 16384];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 || send(&pump_out, Kind::Data, &buf[..n]).is_err() {
                break;
            }
        }
    });
    let waiter = {
        let out = out.clone();
        let pid = child.id();
        thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            let _ = pump.join();
            let _ = send(&out, Kind::Exit, &proto::exit_payload(code));
            let _ = out.lock().unwrap().shutdown(std::net::Shutdown::Both);
            pid
        })
    };
    while let Ok((kind, p)) = read_frame(&mut stream) {
        match kind {
            Kind::Stdin => {
                let _ = writer.write_all(&p);
            }
            Kind::Resize => {
                let t = String::from_utf8_lossy(&p).into_owned();
                let mut it = t.split_whitespace().filter_map(|v| v.parse::<u16>().ok());
                if let (Some(c), Some(r)) = (it.next(), it.next()) {
                    set_winsize(master_fd, c, r);
                }
            }
            _ => {}
        }
    }
    // client went away: hang the terminal up so the shell exits
    drop(writer);
    drop(master);
    let pid = waiter.join().unwrap_or(0);
    if pid != 0 {
        unsafe { libc::kill(-(pid as i32), libc::SIGHUP) };
    }
    Ok(())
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
                eprintln!("tdtd: unknown argument `{other}`\nusage: tdtd [--root [--auth file] [--iface name]] [--service] [--bind addr:port] [--config dir]");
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
    // release root daemon: only connections through the USB interface, none from the device itself (a listener on
    // loopback, only ever the tests', is reachable from the device only anyway)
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
        // die with taunus-shell: developer mode is the shell's to switch (OpenRC services stay up on their own)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_line() {
        assert_eq!(
            lock_state("state home under home\nlock locked\nwindow a [] \"x\"\n"),
            Some(true)
        );
        assert_eq!(lock_state("state app under app\nlock unlocked\n"), Some(false));
        // an older shell without the line: cannot tell
        assert_eq!(lock_state("state home under home\n"), None);
        assert_eq!(lock_state(""), None);
    }

    #[test]
    fn root_authorization() {
        let k = "ab".repeat(32);
        let a = parse_auth(&format!("expires 100\nkey {k}\n"));
        assert_eq!(a, Some((100, vec![k.clone()])));
        assert_eq!(root_refusal(a.clone(), &k, 99), None);
        assert!(root_refusal(a.clone(), &k, 100).unwrap().contains("run out"));
        assert!(root_refusal(a, &"cd".repeat(32), 99).unwrap().contains("not the one"));
        assert!(root_refusal(None, &k, 0).unwrap().contains("off"));
        // 0 = never runs out (debug builds)
        assert_eq!(root_refusal(parse_auth(&format!("expires 0\nkey {k}\n")), &k, u64::MAX), None);
        // anything odd: no authorization at all
        assert_eq!(parse_auth(&format!("key {k}\n")), None);
        assert_eq!(parse_auth(&format!("expires 1\nkey {}\n", "AB".repeat(32))), None);
        assert_eq!(parse_auth(&format!("expires 1\nkey {k}\nnet any\n")), None);
    }

    #[test]
    fn only_root_files_count() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("tdtd-auth-{}", std::process::id()));
        fs::write(&p, format!("expires 0\nkey {}\n", "ab".repeat(32))).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(root_auth(&p).is_some());
        fs::set_permissions(&p, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(root_auth(&p).is_none());
        fs::remove_file(&p).unwrap();
        assert!(root_auth(&p).is_none());
    }

    #[test]
    fn connections_from_the_device_itself_are_local() {
        assert!(local_address("127.0.0.1".parse().unwrap()));
        assert!(local_address("::1".parse().unwrap()));
        // TEST-NET: nobody's address
        assert!(!local_address("192.0.2.7".parse().unwrap()));
        // every address of this machine
        unsafe {
            let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
            assert_eq!(libc::getifaddrs(&mut list), 0);
            let mut p = list;
            while !p.is_null() {
                let a = (*p).ifa_addr;
                if !a.is_null() && (*a).sa_family as i32 == libc::AF_INET {
                    let sin = &*(a as *const libc::sockaddr_in);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    assert!(local_address(ip.into()), "{ip}");
                    assert!(local_address(ip.to_ipv6_mapped().into()), "{ip} mapped");
                }
                p = (*p).ifa_next;
            }
            libc::freeifaddrs(list);
        }
    }

    #[test]
    fn listen_on_one_interface() {
        let l = listen("127.0.0.1:0", Some("lo")).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
        assert!(listen("127.0.0.1:0", Some("no-such-if0")).is_err());
    }
}
