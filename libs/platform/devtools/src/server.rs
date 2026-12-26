//! Per app: a socket that answers `dump` with the markup of its visible windows (for `tdt layout`),
//! and a watch on settings.json that switches the layout bounds overlay.
//!
//! Socket: `$XDG_RUNTIME_DIR/taunus-devtools/<app>.<pid>.sock`; the request is one line, the answer
//! is the text, then the connection closes. Answers only while developer mode is on.
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use taunus_core::settings::Settings;

pub fn socket_dir() -> PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-devtools")
}

/// Start the socket and the settings watch. Call once, from the UI thread, after `register`.
pub fn serve(app: &str) {
    watch_settings();
    let dir = socket_dir();
    let _ = std::fs::create_dir_all(&dir);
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
    let _ = std::thread::Builder::new().name("taunus-devtools".into()).spawn(move || {
        for conn in listener.incoming().flatten() {
            let app = app.clone();
            std::thread::spawn(move || answer(conn, &app));
        }
    });
}

fn answer(mut conn: UnixStream, app: &str) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
    let mut req = String::new();
    let _ = BufReader::new(&conn).read_line(&mut req);
    let reply = match req.trim() {
        _ if !Settings::load().developer() => "developer mode is off\n".to_string(),
        "dump" => {
            let (tx, rx) = std::sync::mpsc::channel();
            let name = app.to_string();
            let _ = slint::invoke_from_event_loop(move || {
                let _ = tx.send(crate::dump_all(&name));
            });
            rx.recv_timeout(Duration::from_secs(3))
                .unwrap_or_else(|_| format!("// {app}: no answer from the UI thread\n"))
        }
        other => format!("unknown request `{other}` (dump)\n"),
    };
    let _ = conn.write_all(reply.as_bytes());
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
                crate::redraw_all();
            }
        }
    };
    check();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_secs(1), check);
    std::mem::forget(t); // for the life of the app
}
