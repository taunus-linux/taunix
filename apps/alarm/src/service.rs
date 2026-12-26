//! The connection to taunus-clockd: requests out, state in.
use crate::{view, AlarmWindow};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::time::Duration;
use taunus_clockd::Clock as Model_;

thread_local! {
    static CONN: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
}

fn write_request(conn: Option<&mut impl Write>, v: &serde_json::Value) -> Result<(), String> {
    let s = conn.ok_or("not connected")?;
    s.write_all(format!("{v}\n").as_bytes()).map_err(|e| e.to_string())
}

/// Send a request to taunus-clockd.
pub fn send(v: serde_json::Value) {
    CONN.with(|c| {
        if let Err(e) = write_request(c.borrow_mut().as_mut(), &v) {
            eprintln!("taunus-alarm: request to taunus-clockd lost: {e}");
        }
    });
}

/// Connect, starting the service if it is not running (normally the session starts it).
fn connect() -> Option<UnixStream> {
    let path = taunus_clockd::socket();
    if let Ok(s) = UnixStream::connect(&path) {
        return Some(s);
    }
    let mut c = std::process::Command::new("taunus-clockd");
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    match c.spawn() {
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => eprintln!("taunus-alarm: starting taunus-clockd: {e}"),
    }
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(s) = UnixStream::connect(&path) {
            return Some(s);
        }
    }
    eprintln!("taunus-alarm: cannot reach taunus-clockd at {}", path.display());
    None
}

/// The state in one line from the service.
fn parse_state(line: &str) -> Result<Model_, String> {
    let v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    serde_json::from_value(v["clock"].clone()).map_err(|e| e.to_string())
}

/// Show every state the service pushes, reconnecting when the connection ends.
pub fn listen(weak: slint::Weak<AlarmWindow>) {
    std::thread::spawn(move || loop {
        if let Some(s) = connect() {
            match s.try_clone() {
                Ok(w) => {
                    let _ = weak
                        .upgrade_in_event_loop(move |_| CONN.with(|c| *c.borrow_mut() = Some(w)));
                }
                Err(e) => eprintln!("taunus-alarm: cannot send to taunus-clockd: {e}"),
            }
            for line in BufReader::new(s).lines() {
                let line = match line {
                    Ok(l) => l,
                    Err(e) => {
                        eprintln!("taunus-alarm: reading from taunus-clockd: {e}");
                        break;
                    }
                };
                match parse_state(&line) {
                    Ok(m) => {
                        let _ = weak.upgrade_in_event_loop(move |ui| view::update(&ui, m));
                    }
                    Err(e) => eprintln!("taunus-alarm: bad state from taunus-clockd: {e}"),
                }
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_one_json_line() {
        let mut out = Vec::new();
        write_request(Some(&mut out), &serde_json::json!({ "delete": 3 })).unwrap();
        assert_eq!(out, b"{\"delete\":3}\n");
    }

    #[test]
    fn a_lost_request_is_reported() {
        let v = serde_json::json!({});
        assert!(write_request(None::<&mut Vec<u8>>, &v).is_err());
        let mut full: &mut [u8] = &mut [];
        assert!(write_request(Some(&mut full), &v).is_err());
    }

    #[test]
    fn a_bad_state_line_is_reported() {
        assert!(parse_state("nonsense").is_err());
        assert!(parse_state("{\"now\":1}").is_err());
        let line = serde_json::json!({ "clock": Model_::default(), "now": 1 }).to_string();
        assert_eq!(parse_state(&line), Ok(Model_::default()));
    }
}
