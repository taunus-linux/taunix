//! The socket to the shell, `$XDG_RUNTIME_DIR/taunus-cast.sock` (JSON lines, mode 0600).
//!
//! To clients: `{"phone": {device, title, artist, album, duration, position (ms), status, controls,
//! art}}` or `{"phone": null}` on every change, and `{"volume": 0.54}` when the phone moved the
//! speaker's level. From clients: `{"control": "play"|"pause"|"next"|"previous"}`, and `{"volume":
//! 0.54}` when the speaker's level was set here (the shell's slider and keys): the phone follows at
//! once. Other changes are found by polling.
use crate::phones::Ev;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// What a client asks for.
#[derive(Debug, PartialEq)]
pub enum Request {
    /// the speaker's level was set, 0..1
    Volume(f32),
    /// a button of the phone's player (checked by `bluez::control`)
    Control(String),
}

impl Request {
    /// None: not JSON, or neither of the two.
    pub fn parse(line: &str) -> Option<Request> {
        let v: serde_json::Value = serde_json::from_str(line).ok()?;
        if let Some(level) = v["volume"].as_f64() {
            return Some(Request::Volume(level.clamp(0.0, 1.0) as f32));
        }
        v["control"].as_str().map(|c| Request::Control(c.into()))
    }
}

pub fn line(v: serde_json::Value) -> String {
    format!("{v}\n")
}

fn path() -> PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-cast.sock")
}

/// Accepts clients on a thread; each one and each of its lines arrive as events.
pub fn serve(tx: Sender<Ev>) {
    let path = path();
    let _ = std::fs::remove_file(&path); // a stale one; bind reports what is left
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-castd: {}: {e}", path.display());
            return;
        }
    };
    if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)) {
        eprintln!("taunus-castd: {}: permissions: {e}", path.display());
    }
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            if let Err(e) = welcome(s, &tx) {
                eprintln!("taunus-castd: client: {e}");
            }
            // send fails only when the worker is gone, and then so are we
        }
    });
}

fn welcome(s: UnixStream, tx: &Sender<Ev>) -> std::io::Result<()> {
    // a client that stops reading is dropped (its write fails) instead of stopping us
    s.set_write_timeout(Some(Duration::from_millis(500)))?;
    let reader = s.try_clone()?;
    let lines = tx.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            if lines.send(Ev::Line(line)).is_err() {
                break;
            }
        }
    });
    let _ = tx.send(Ev::Client(s));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_checked() {
        assert_eq!(Request::parse(r#"{"volume": 0.5}"#), Some(Request::Volume(0.5)));
        assert_eq!(Request::parse(r#"{"volume": 7}"#), Some(Request::Volume(1.0)));
        assert_eq!(Request::parse(r#"{"volume": -1}"#), Some(Request::Volume(0.0)));
        assert_eq!(Request::parse(r#"{"control": "next"}"#), Some(Request::Control("next".into())));
        assert_eq!(Request::parse(r#"{"volume": "loud"}"#), None);
        assert_eq!(Request::parse("not json"), None);
    }
}
