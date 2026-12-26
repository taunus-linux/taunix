//! Client of taunus-authd, the only holder of the device passcode (it answers only the shell and
//! Settings). The passcode is set, changed and removed only in the window authd opens
//! (`open_passcode_window`).
//!
//! One request per connection: the service checks who connected, says `ready`, then takes one line.
//! Writing before `ready` is refused (that is how it tells a program that connected and then turned
//! into the shell apart from the shell itself).
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub const SOCKET: &str = "/run/taunus-authd.sock";

/// What the service knows about the passcode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    /// no passcode
    None,
    /// a passcode of `length` digits; codes are checked again in `wait` seconds
    Set { length: usize, wait: u64 },
}

impl Status {
    pub fn parse(s: &str) -> Option<Status> {
        let w: Vec<&str> = s.split_whitespace().collect();
        match w[..] {
            ["none"] => Some(Status::None),
            ["set", n, wait] => {
                Some(Status::Set { length: n.parse().ok()?, wait: wait.parse().ok()? })
            }
            _ => None,
        }
    }

    pub fn render(&self) -> String {
        match self {
            Status::None => "none".into(),
            Status::Set { length, wait } => format!("set {length} {wait}"),
        }
    }

    pub fn length(&self) -> Option<usize> {
        match self {
            Status::Set { length, .. } => Some(*length),
            Status::None => None,
        }
    }
}

fn line(r: &mut BufReader<UnixStream>) -> Result<String, String> {
    let mut l = String::new();
    r.read_line(&mut l).map_err(|e| e.to_string())?;
    Ok(l.trim().to_string())
}

/// Connect, wait for `ready`, send `req`; the reader for the answers.
fn open(req: &str, reply_timeout: Duration) -> Result<BufReader<UnixStream>, String> {
    let s =
        UnixStream::connect(SOCKET).map_err(|e| format!("the auth service is not running: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok();
    s.set_write_timeout(Some(Duration::from_secs(5))).ok();
    let mut r = BufReader::new(s);
    let hello = line(&mut r)?;
    if hello != "ready" {
        return Err(if hello.is_empty() { "refused".into() } else { hello });
    }
    writeln!(r.get_mut(), "{req}").map_err(|e| e.to_string())?;
    r.get_mut().set_read_timeout(Some(reply_timeout)).ok();
    Ok(r)
}

/// One request, its answer line.
pub fn request(req: &str) -> Result<String, String> {
    // checking a passcode takes a moment on the device, twice when it is changed
    line(&mut open(req, Duration::from_secs(10))?)
}

pub fn status() -> Result<Status, String> {
    let r = request("status")?;
    Status::parse(&r).ok_or(r)
}

/// Check a code against the passcode (counts toward the wrong-code delay): `ok`, `wrong`, `wait
/// SECONDS`, `nopasscode`.
pub fn check(code: &str) -> Result<String, String> {
    request(&format!("check {code}"))
}

/// Ask the service to open the passcode window (`kind`: "on", "change" or "off"): `ok`, `busy` or
/// `refused`. The passcode is only set, changed or removed in that window, never by the program
/// that asks.
pub fn open_passcode_window(kind: &str) -> Result<String, String> {
    request(&format!("passcode open {kind}"))
}

/// Close the passcode window without changing anything.
pub fn close_passcode_window() -> Result<String, String> {
    request("passcode close")
}

/// `open` while the passcode window is open, else `idle`.
pub fn passcode_window() -> Result<String, String> {
    request("passcode state")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips() {
        for s in [Status::None, Status::Set { length: 6, wait: 30 }] {
            assert_eq!(Status::parse(&s.render()), Some(s));
        }
        assert_eq!(Status::parse("set x 0"), None);
        assert_eq!(Status::parse("refused"), None);
        assert_eq!(Status::Set { length: 4, wait: 0 }.length(), Some(4));
    }
}
