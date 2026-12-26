//! Per app: a socket that answers `dump` with the markup of its visible windows (for `tdt layout`),
//! and a watch on settings.json that switches the layout bounds overlay.
//!
//! Socket: `$XDG_RUNTIME_DIR/taunus-devtools/<app>.<pid>.sock`; the request is one line, the answer
//! is the text, then the connection closes. Answers only while developer mode is on.
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use taunus_core::settings::Settings;

/// Longest request line that is read (`dump` is all there is).
const MAX_REQUEST: u64 = 64;

/// Where every app puts its devtools socket.
pub fn socket_dir() -> PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-devtools")
}

/// Start the socket and the settings watch. Call once, from the UI thread, after `register`.
/// Failures are logged to stderr; the app runs on without the socket.
pub fn serve(app: &str) {
    watch_settings();
    let dir = socket_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("taunus-devtools: {}: {e}", dir.display());
    }
    let path = dir.join(format!("{app}.{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-devtools: {}: {e}", path.display());
            return;
        }
    };
    let app = app.to_string();
    let spawned = std::thread::Builder::new()
        .name("taunus-devtools".into())
        .spawn(move || accept(&listener, &app));
    if let Err(e) = spawned {
        eprintln!("taunus-devtools: no socket thread: {e}");
    }
}

fn accept(listener: &UnixListener, app: &str) {
    let mut failed = false;
    for conn in listener.incoming() {
        match conn {
            Ok(conn) => {
                let app = app.to_string();
                std::thread::spawn(move || answer(conn, &app));
            }
            // once: an error that stays would flood the log
            Err(e) if !failed => {
                failed = true;
                eprintln!("taunus-devtools: accept: {e}");
            }
            Err(_) => {}
        }
    }
}

/// The request line, cut off after [`MAX_REQUEST`] bytes.
fn read_request(conn: impl Read) -> String {
    let mut req = String::new();
    if let Err(e) = BufReader::new(conn.take(MAX_REQUEST)).read_line(&mut req) {
        eprintln!("taunus-devtools: request: {e}");
    }
    req
}

fn answer(mut conn: UnixStream, app: &str) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
    let req = read_request(&conn);
    let reply = match req.trim() {
        _ if !Settings::load().developer() => "developer mode is off\n".to_string(),
        "dump" => {
            let (tx, rx) = std::sync::mpsc::channel();
            let name = app.to_string();
            let _ = slint::invoke_from_event_loop(move || {
                let _ = tx.send(crate::windows::dump_all(&name));
            });
            rx.recv_timeout(Duration::from_secs(3))
                .unwrap_or_else(|_| format!("// {app}: no answer from the UI thread\n"))
        }
        other => format!("unknown request `{other}` (dump)\n"),
    };
    if let Err(e) = conn.write_all(reply.as_bytes()) {
        eprintln!("taunus-devtools: reply: {e}");
    }
}

/// settings.json is small: check its time stamp once a second, re-read it when it changed.
fn watch_settings() {
    let file = Settings::file(&taunus_core::paths::config_dir());
    let mut seen: Option<SystemTime> = None;
    let mut check = move || {
        let m = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
        if m != seen || seen.is_none() {
            seen = m;
            if crate::bounds::set_enabled(Settings::load().layout_bounds()) {
                crate::windows::redraw_all();
            }
        }
    };
    check();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_secs(1), check);
    std::mem::forget(t); // for the life of the app
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_one_bounded_line() {
        assert_eq!(read_request(&b"dump\nmore"[..]), "dump\n");
        assert_eq!(read_request(&[b'a'; 1000][..]).len() as u64, MAX_REQUEST);
    }
}
