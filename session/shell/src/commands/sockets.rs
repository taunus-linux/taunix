//! The control socket, the passcode-proof socket and the CLI that talks to the running shell.
use crate::*;

/// The control socket: one plain-text command per connection, the answer (if any) goes back.
pub fn listen() {
    let path = taunus_core::paths::control_socket();
    let _ = std::fs::remove_file(&path);
    let listener = match std::os::unix::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-shell: control socket {}: {e}", path.display());
            return;
        }
    };
    let spawned = std::thread::Builder::new().name("taunus-control".into()).spawn(move || {
        use std::io::{Read, Write};
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { continue };
            // a client that connects and says nothing must not hold up the others
            let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
            let mut buf = [0u8; 256];
            let mut n = 0;
            while n < buf.len() {
                match conn.read(&mut buf[n..]) {
                    Ok(0) | Err(_) => break,
                    Ok(k) => n += k,
                }
            }
            let data = String::from_utf8_lossy(&buf[..n]).trim().to_string();
            if data.is_empty() {
                continue;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = slint::invoke_from_event_loop(move || {
                let r = with(|sh| sh.command(&data)).unwrap_or_default();
                let _ = tx.send(r);
            });
            if let Ok(reply) = rx.recv_timeout(Duration::from_secs(2)) {
                let _ = conn.write_all(reply.as_bytes());
            }
        }
    });
    crate::report::check("control socket thread", spawned);
}

/// Programs ask here for a proof that the user knows the passcode (taunus_core::attest): "PURPOSE
/// NONCE\n". The passcode screen opens; the answer is the signed token, "denied" or an error word.
/// Each request waits in its own thread.
pub fn listen_auth() {
    use std::io::{BufRead, BufReader, Read, Write};
    let path = taunus_core::attest::request_socket();
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else {
        eprintln!("taunus-shell: auth socket {}: cannot bind", path.display());
        return;
    };
    let spawned = std::thread::Builder::new().name("taunus-auth".into()).spawn(move || {
        for conn in listener.incoming() {
            let Ok(conn) = conn else { continue };
            std::thread::spawn(move || {
                let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                if BufReader::new((&conn).take(256)).read_line(&mut line).is_err() {
                    return;
                }
                let f: Vec<&str> = line.trim().split(' ').collect();
                let mut conn = conn;
                let [purpose, nonce] = f[..] else {
                    let _ = writeln!(conn, "bad request");
                    return;
                };
                // companion.*: only the shell's own pairing card asks for those (no app may raise
                // that prompt)
                let own = purpose.starts_with("companion.");
                if own
                    || !taunus_core::attest::purpose_ok(purpose)
                    || !taunus_core::attest::nonce_ok(nonce)
                {
                    let _ = writeln!(conn, "bad purpose or nonce");
                    return;
                }
                let who = peer_name(&conn);
                let (tx, rx) = std::sync::mpsc::channel();
                let req = applock::Attest {
                    purpose: purpose.into(),
                    nonce: nonce.into(),
                    who,
                    reply: tx,
                };
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.attest_begin(req));
                });
                let answer =
                    rx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| "timeout".into());
                let _ = writeln!(conn, "{answer}");
            });
        }
    });
    crate::report::check("auth socket thread", spawned);
}

/// The name of the program on the other end of a socket (what it says it is: /proc/PID/comm).
fn peer_name(s: &std::os::unix::net::UnixStream) -> String {
    use std::os::fd::AsRawFd;
    let mut cr = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cr as *mut _ as *mut _,
            &mut len,
        )
    };
    if r != 0 {
        return t!("shell.an-app");
    }
    std::fs::read_to_string(format!("/proc/{}/comm", cr.pid))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| t!("shell.an-app"))
}

/// CLI: send one command to the running shell and print the answer.
pub fn client(cmd: &str) -> ! {
    use std::io::{Read, Write};
    let path = taunus_core::paths::control_socket();
    match std::os::unix::net::UnixStream::connect(&path) {
        Ok(mut s) => {
            let _ = s.write_all(cmd.as_bytes());
            let _ = s.shutdown(std::net::Shutdown::Write);
            let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            print!("{out}");
            std::process::exit(0)
        }
        Err(_) => {
            eprintln!("taunus-shell is not running");
            std::process::exit(1)
        }
    }
}

pub const CLI: &[&str] = &[
    "--ring",
    "--ring-end",
    "--home",
    "--recents",
    "--settings",
    "--textsize",
    "--hud",
    "--media",
    "--privacy",
    "--bar",
    "--screenoff",
    "--lock",
    "--developer",
    "--kbd",
    "--ktouch",
    "--kstate",
    "--open",
    "--sim",
    "--state",
    "--fps",
    "--wallpaper",
    "--update",
    "--ping",
    "--key",
    "--back",
    "--vkey",
    "--sync",
];
