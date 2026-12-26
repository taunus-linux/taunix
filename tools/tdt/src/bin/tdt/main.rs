//! tdt: Taunus debug tool, the PC side. Like adb, for devices running Taunus.
//! Needs developer mode on the device (Settings > About > tap the device name 5 times).
mod commands;
mod session;
mod shell;
mod transfer;
mod usage;

use std::net::TcpStream;
use std::process::exit;
use std::sync::atomic::Ordering;

use tdt::keys::{self, fingerprint};

use crate::session::{connect, connect_as, die, ROOT};
use crate::shell::shell;
use crate::transfer::{pull, push};
use crate::usage::USAGE;

fn key(rest: &[String]) -> i32 {
    let k = keys::host_key().unwrap_or_else(|e| die(&e.to_string()));
    let pub_bytes = k.verifying_key().to_bytes();
    if rest.first().map(String::as_str) == Some("--hex") {
        println!("{}", keys::hex(&pub_bytes));
    } else {
        println!("{}", fingerprint(&pub_bytes));
    }
    0
}

fn forget(host: &str, rest: &[String]) -> i32 {
    let h = rest.first().cloned().unwrap_or_else(|| host.to_string());
    match keys::forget(&keys::known_hosts(), &h) {
        Ok(true) => {
            println!("forgot the device keys of {h}");
            0
        }
        Ok(false) => {
            println!("no device keys remembered for {h}");
            0
        }
        Err(e) => die(&e.to_string()),
    }
}

/// `tdt devices`: reachable, allowed, and whether the root daemon answers.
fn devices(host: &str) -> i32 {
    match connect(host) {
        Ok(mut s) => {
            s.request("info", "").ok();
            let mut text = Vec::new();
            s.drain(&mut text);
            let root = if host.contains(':') {
                ""
            } else if connect_as(host, true).is_ok() {
                "root: on"
            } else {
                "root: off"
            };
            println!(
                "{host}\tdevice\t{} {root}",
                String::from_utf8_lossy(&text).replace('\n', " ").trim()
            );
            0
        }
        Err(e) => {
            println!("{host}\toffline\t{e}");
            1
        }
    }
}

/// `tdt mirror` (window) and `tdt control` (no window): both drive the device from this computer's
/// input.
fn remote(host: &str, rest: &[String], window: bool) -> i32 {
    if ROOT.load(Ordering::Relaxed) {
        die("remote control is not available over the root connection");
    }
    let layout = match rest {
        [] => None,
        [flag, l] if flag == "--layout" => Some(l.as_str()),
        _ => die("usage: tdt mirror|control [--layout L[:V]]"),
    };
    let s = connect(host).unwrap_or_else(|e| die(&e));
    let result = if window {
        mirror(s.stream, layout)
    } else {
        tdt::control::capture::run(s.stream, layout)
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("tdt: {e}");
            1
        }
    }
}

#[cfg(feature = "gui")]
fn mirror(stream: TcpStream, layout: Option<&str>) -> Result<(), String> {
    tdt::viewer::run(stream, layout)
}

#[cfg(not(feature = "gui"))]
fn mirror(_: TcpStream, _: Option<&str>) -> Result<(), String> {
    Err("this tdt was built without the `gui` feature".into())
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut host = std::env::var("TDT_HOST").unwrap_or_else(|_| "172.16.42.1".into());
    // global options may come in any order before the command, and --root right after it too (`tdt
    // shell --root`)
    loop {
        match args.first().map(String::as_str) {
            Some("-H") => {
                if args.len() < 2 {
                    die("-H needs a host");
                }
                host = args[1].clone();
                args.drain(..2);
            }
            Some("--root") => {
                ROOT.store(true, Ordering::Relaxed);
                args.remove(0);
            }
            _ => break,
        }
    }
    if args.len() > 1 && args[1] == "--root" {
        ROOT.store(true, Ordering::Relaxed);
        args.remove(1);
    }
    let default_cmd = if ROOT.load(Ordering::Relaxed) { "shell" } else { "help" };
    let cmd = args.first().cloned().unwrap_or_else(|| default_cmd.into());
    let rest = &args[args.len().min(1)..];
    let code = match cmd.as_str() {
        "help" | "-h" | "--help" => {
            println!("{USAGE}");
            0
        }
        "key" => key(rest),
        "forget" => forget(&host, rest),
        "devices" => devices(&host),
        "shell" => shell(&host, rest),
        "push" => push(&host, rest),
        "pull" => pull(&host, rest),
        "ui" => commands::ui(&host, rest),
        "press" => commands::press(&host, rest),
        "screenshot" => commands::screenshot(&host, rest),
        "layout" => commands::layout(&host, rest),
        "reboot" | "shutdown" | "poweroff" => commands::power(&host, &cmd, rest),
        "mirror" => remote(&host, rest, true),
        "control" => remote(&host, rest, false),
        "type" => commands::type_text(&host, rest),
        "tap" | "swipe" => commands::touch(&host, &cmd, rest),
        "input" => commands::input(&host, rest),
        other => {
            eprintln!("tdt: unknown command `{other}`\n\n{USAGE}");
            2
        }
    };
    exit(code);
}
