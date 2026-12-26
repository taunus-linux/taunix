//! The commands that send one request to the device.
use std::io::{self, BufRead, Read, Write};
use std::time::Duration;

use tdt::seq;

use crate::session::{connect_as, die, simple};
use crate::shell::shell;

/// `tdt ui`: the arguments go to taunus-shell, quoted for the device's shell.
pub(crate) fn ui(host: &str, rest: &[String]) -> i32 {
    if rest.is_empty() {
        die("usage: tdt ui <taunus-shell args>, e.g. tdt ui --home");
    }
    let quoted: Vec<String> =
        rest.iter().map(|a| format!("'{}'", a.replace('\'', "'\\''"))).collect();
    shell(host, &["taunus-shell".to_string(), quoted.join(" ")])
}

pub(crate) fn press(host: &str, rest: &[String]) -> i32 {
    let Some(code) = rest.first().and_then(|k| key_code(k)) else {
        die("usage: tdt press up|down|left|right|ok|back|home|menu|vol-up|vol-down|mute|power");
    };
    shell(host, &["taunus-shell".to_string(), format!("--vkey {code}")])
}

/// `tdt press` names → evdev codes (what a remote sends).
fn key_code(name: &str) -> Option<u32> {
    Some(match name {
        "up" => 103,
        "down" => 108,
        "left" => 105,
        "right" => 106,
        "ok" => 352,
        "back" => 158,
        "home" => 172,
        "menu" => 139,
        "vol-up" => 115,
        "vol-down" => 114,
        "mute" => 113,
        "power" => 116,
        _ => return None,
    })
}

fn timestamp() -> String {
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

pub(crate) fn screenshot(host: &str, rest: &[String]) -> i32 {
    let target = rest.first().cloned().unwrap_or_else(|| format!("screenshot-{}.png", timestamp()));
    let mut png = Vec::new();
    let code = simple(host, "screenshot", "", &mut png);
    if code == 0 {
        if target == "-" {
            io::stdout().write_all(&png).unwrap_or_else(|e| die(&e.to_string()));
        } else {
            std::fs::write(&target, &png).unwrap_or_else(|e| die(&format!("{target}: {e}")));
            eprintln!("{target} ({} KiB)", png.len() / 1024);
        }
    }
    code
}

pub(crate) fn layout(host: &str, rest: &[String]) -> i32 {
    let mut filter = String::new();
    let mut target = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-a" | "--app" => {
                filter = it.next().cloned().unwrap_or_else(|| die("-a needs an app name"))
            }
            f => target = Some(f.to_string()),
        }
    }
    let mut text = Vec::new();
    let code = simple(host, &format!("layout {filter}"), "", &mut text);
    if code == 0 {
        match target.as_deref() {
            None | Some("-") => {
                io::stdout().write_all(&text).unwrap_or_else(|e| die(&e.to_string()))
            }
            Some(t) => {
                std::fs::write(t, &text).unwrap_or_else(|e| die(&format!("{t}: {e}")));
                eprintln!("{t} ({} lines)", text.split(|b| *b == b'\n').count().saturating_sub(1));
            }
        }
    }
    code
}

/// `tdt reboot` / `shutdown` / `poweroff`.
pub(crate) fn power(host: &str, cmd: &str, rest: &[String]) -> i32 {
    let verb = if cmd == "reboot" { "reboot" } else { "shutdown" };
    let recovery = verb == "reboot" && rest.iter().any(|a| a == "recovery" || a == "--recovery");
    let req = if recovery { "reboot recovery" } else { verb };
    let code = simple(host, req, "", io::sink());
    let wait = !recovery && rest.iter().any(|a| a == "-w" || a == "--wait");
    if code == 0 && verb == "reboot" && wait {
        wait_reboot(host)
    } else {
        if code == 0 {
            eprintln!(
                "{}",
                if recovery {
                    "restarting into recovery"
                } else if verb == "reboot" {
                    "restarting"
                } else {
                    "switching off"
                }
            );
        }
        code
    }
}

/// After `reboot`: wait for the device to go away and to answer again.
fn wait_reboot(host: &str) -> i32 {
    let step = |phase: &str, until_up: bool, secs: u64| -> bool {
        eprint!("{phase}");
        let end = std::time::Instant::now() + Duration::from_secs(secs);
        while std::time::Instant::now() < end {
            if connect_as(host, false).is_ok() == until_up {
                eprintln!(" ok");
                return true;
            }
            eprint!(".");
            std::thread::sleep(Duration::from_secs(2));
        }
        eprintln!(" timed out");
        false
    };
    if step("restarting", false, 60) && step("waiting for the device", true, 300) {
        0
    } else {
        1
    }
}

/// The text to type for `tdt type -s`: a line from stdin. On a terminal it is asked for without
/// echo and taken when Enter is pressed; from a pipe it is everything up to the last newline.
fn read_secret() -> String {
    use std::io::IsTerminal;
    let stdin = io::stdin();
    let mut line = String::new();
    if stdin.is_terminal() {
        eprint!("Text to type (hidden), then Enter: ");
        let fd = libc::STDIN_FILENO;
        let mut old: libc::termios = unsafe { std::mem::zeroed() };
        let have = unsafe { libc::tcgetattr(fd, &mut old) } == 0;
        if have {
            let mut raw = old;
            raw.c_lflag &= !libc::ECHO;
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) };
        }
        let read = stdin.lock().read_line(&mut line);
        if have {
            unsafe { libc::tcsetattr(fd, libc::TCSANOW, &old) };
        }
        eprintln!();
        if read.is_err() {
            die("cannot read stdin");
        }
    } else {
        stdin.lock().read_to_string(&mut line).unwrap_or_else(|_| die("cannot read stdin"));
    }
    line.trim_end_matches(['\n', '\r']).to_string()
}

pub(crate) fn type_text(host: &str, rest: &[String]) -> i32 {
    let (mut secret, mut enter, mut words) = (false, false, Vec::new());
    for a in rest.iter() {
        match a.as_str() {
            "-s" | "--secret" => secret = true,
            "-e" | "--enter" => enter = true,
            _ => words.push(a.clone()),
        }
    }
    let text = if secret {
        if !words.is_empty() {
            die("tdt type -s reads the text from stdin: do not put it on the command line");
        }
        read_secret()
    } else {
        words.join(" ")
    };
    if text.is_empty() {
        die("usage: tdt type [-s] [-e] [text]");
    }
    simple(host, if enter { "type enter" } else { "type" }, &text, io::sink())
}

/// `tdt tap` / `swipe`: a one-step sequence, checked here before it is sent.
pub(crate) fn touch(host: &str, cmd: &str, rest: &[String]) -> i32 {
    let body = format!("{cmd} {}", rest.join(" "));
    seq::parse(&body).unwrap_or_else(|e| die(&e));
    simple(host, "input", &body, io::sink())
}

pub(crate) fn input(host: &str, rest: &[String]) -> i32 {
    let body = if rest.first().map(String::as_str) == Some("-f") {
        let name = rest.get(1).unwrap_or_else(|| die("-f needs a file"));
        if name == "-" {
            let mut s = String::new();
            io::stdin().read_to_string(&mut s).ok();
            s
        } else {
            std::fs::read_to_string(name).unwrap_or_else(|e| die(&format!("{name}: {e}")))
        }
    } else {
        rest.join(" ")
    };
    seq::parse(&body).unwrap_or_else(|e| die(&e));
    simple(host, "input", &body, io::sink())
}
