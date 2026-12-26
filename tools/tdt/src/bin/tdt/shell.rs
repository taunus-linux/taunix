//! `tdt shell`: a command, or an interactive terminal.
use std::io::{self, Read};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use tdt::proto::{write_frame, Kind};

use crate::session::{connect, die};

fn term_size() -> (u16, u16) {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) } == 0 && ws.ws_col > 0 {
        (ws.ws_col, ws.ws_row)
    } else {
        (80, 24)
    }
}

struct RawMode(libc::termios);

impl RawMode {
    fn enter() -> Option<RawMode> {
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(0, &mut t) } != 0 {
            return None;
        }
        let saved = t;
        unsafe { libc::cfmakeraw(&mut t) };
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &t) };
        Some(RawMode(saved))
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.0) };
    }
}

fn forward_stdin(out: Arc<Mutex<TcpStream>>) {
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut stdin = io::stdin().lock();
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => {
                    let _ = write_frame(&mut *out.lock().unwrap(), Kind::Eof, b"");
                    break;
                }
                Ok(n) => {
                    if write_frame(&mut *out.lock().unwrap(), Kind::Stdin, &buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

pub(crate) fn shell(host: &str, cmd: &[String]) -> i32 {
    let mut s = connect(host).unwrap_or_else(|e| die(&e));
    let tty = unsafe { libc::isatty(0) == 1 && libc::isatty(1) == 1 };
    if !cmd.is_empty() {
        s.request(&format!("exec {}", cmd.join(" ")), "").unwrap_or_else(|e| die(&e.to_string()));
        forward_stdin(s.out.clone());
        return s.drain(io::stdout());
    }
    if !tty {
        die("interactive shell needs a terminal; give a command: tdt shell <command>");
    }
    let (c, r) = term_size();
    let term = std::env::var("TERM").unwrap_or_else(|_| "xterm-256color".into());
    s.request(&format!("shell {c} {r} {term}"), "").unwrap_or_else(|e| die(&e.to_string()));
    let _raw = RawMode::enter();
    forward_stdin(s.out.clone());
    let out = s.out.clone();
    thread::spawn(move || {
        let mut last = (c, r);
        loop {
            thread::sleep(Duration::from_millis(250));
            let now = term_size();
            if now != last {
                last = now;
                if write_frame(
                    &mut *out.lock().unwrap(),
                    Kind::Resize,
                    format!("{} {}", now.0, now.1).as_bytes(),
                )
                .is_err()
                {
                    break;
                }
            }
        }
    });
    let code = s.drain(io::stdout());
    drop(_raw);
    code
}
