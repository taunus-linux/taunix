//! One connection: handshake, the gates, then the request.
use std::fs;
use std::io;
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tdt::proto::{self, read_frame, Kind};
use tdt::{inject, seq};

use crate::auth::handshake;
use crate::lock::device_locked;
use crate::net::local_address;
use crate::process::{exec, pty_shell};
use crate::transfer::{pull, push};
use crate::{root_mode, send, Out, DEBUG_BUILD};

/// The computer that connected last (`$XDG_RUNTIME_DIR/tdt-peer`): debug builds of taunus-accountsd
/// look for an Ollama server there.
fn note_peer(stream: &TcpStream) {
    if let (Some(d), Ok(a)) = (std::env::var_os("XDG_RUNTIME_DIR"), stream.peer_addr()) {
        if !local_address(a.ip()) {
            let _ = fs::write(PathBuf::from(d).join("tdt-peer"), format!("{}\n", a.ip()));
        }
    }
}

pub(crate) fn serve(mut stream: TcpStream, refuse_local: bool) -> io::Result<()> {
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
    // release builds: nothing but the device's info while it is locked, root daemon too (debug
    // builds: as before)
    if !DEBUG_BUILD && verb != "info" {
        match device_locked() {
            Some(false) => {}
            Some(true) => return fail(&out, "the device is locked: unlock it and try again"),
            None => {
                return fail(
                    &out,
                    "cannot tell whether the device is locked (taunus-shell not running?): \
             unlock it and try again",
                )
            }
        }
    }
    match verb {
        "info" => info(&out),
        "screenshot" => screenshot(&out),
        "input" => input(&out, body),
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
        "reboot" | "shutdown" => power(&out, verb, args),
        "push" => push(stream, out, body),
        "pull" => pull(out, body),
        "exec" => exec(stream, out, args),
        "shell" => pty_shell(stream, out, args),
        _ => fail(&out, &format!("unknown request `{verb}`")),
    }
}

fn info(out: &Out) -> io::Result<()> {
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
    send(out, Kind::Data, info.as_bytes())?;
    send(out, Kind::Exit, &proto::exit_payload(0))
}

fn screenshot(out: &Out) -> io::Result<()> {
    match Command::new("grim").arg("-").stderr(Stdio::piped()).output() {
        Ok(o) if o.status.success() => {
            send(out, Kind::Data, &o.stdout)?;
            send(out, Kind::Exit, &proto::exit_payload(0))
        }
        Ok(o) => {
            send(out, Kind::Err, &o.stderr)?;
            send(out, Kind::Exit, &proto::exit_payload(1))
        }
        Err(e) => fail(out, &format!("grim: {e}")),
    }
}

fn input(out: &Out, body: &str) -> io::Result<()> {
    match seq::parse(body).and_then(|s| inject::run(&s)) {
        Ok(()) => send(out, Kind::Exit, &proto::exit_payload(0)),
        Err(e) => fail(out, &e),
    }
}

/// `reboot [recovery]` / `shutdown`.
fn power(out: &Out, verb: &str, args: &str) -> io::Result<()> {
    let recovery = verb == "reboot" && matches!(args.trim(), "recovery" | "--recovery");
    // answer first: the connection would not survive the command
    finish(out, 0)?;
    std::thread::sleep(Duration::from_millis(300));
    // root directly, the session user through taunus-hwd
    let cmd = if verb == "reboot" { "/usr/local/bin/reboot" } else { "/usr/local/bin/poweroff" };
    let mut c = Command::new(cmd);
    if recovery {
        c.arg("recovery");
    }
    let _ = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    Ok(())
}

pub(crate) fn fail(out: &Out, msg: &str) -> io::Result<()> {
    send(out, Kind::Err, format!("{msg}\n").as_bytes())?;
    send(out, Kind::Exit, &proto::exit_payload(1))
}

pub(crate) fn finish(out: &Out, code: i32) -> io::Result<()> {
    send(out, Kind::Exit, &proto::exit_payload(code))?;
    let _ = out.lock().unwrap().shutdown(std::net::Shutdown::Both);
    Ok(())
}
