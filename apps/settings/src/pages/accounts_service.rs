//! The connection to taunus-accountsd: JSON lines on its socket, kept open while Settings runs.
use super::accounts;
use super::accounts_ollama::MODELS_FOR;
use crate::report::report;
use crate::{Backend, SettingsWindow};
use serde_json::Value;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

thread_local! {
    static CONN: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
}

fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-accountsd.sock")
}

pub fn send(v: Value) {
    CONN.with(|c| {
        if let Some(s) = c.borrow_mut().as_mut() {
            report("accounts service", s.write_all(format!("{v}\n").as_bytes()));
        }
    });
}

/// Connects, starting the service if the session has not.
fn dial() -> Option<UnixStream> {
    if let Ok(s) = UnixStream::connect(socket()) {
        return Some(s);
    }
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new("taunus-accountsd");
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    if let Some(mut child) = report("starting taunus-accountsd", c.spawn()) {
        std::thread::spawn(move || child.wait());
    }
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(s) = UnixStream::connect(socket()) {
            return Some(s);
        }
    }
    None
}

/// Reads what the service says, connecting again whenever it goes away.
pub fn listen(ui: &SettingsWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || loop {
        if let Some(s) = dial() {
            if let Ok(w) = s.try_clone() {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    CONN.with(|c| *c.borrow_mut() = Some(w));
                    ui.global::<Backend>().set_acc_online(true);
                });
            }
            for line in BufReader::new(s).lines() {
                let Ok(line) = line else { break };
                let parsed = serde_json::from_str::<Value>(&line);
                let Some(v) = report("accounts service: bad line", parsed) else { continue };
                let _ = weak.upgrade_in_event_loop(move |ui| accounts::message(&ui, v));
            }
        }
        let _ = weak.upgrade_in_event_loop(|ui| {
            CONN.with(|c| *c.borrow_mut() = None);
            let b = ui.global::<Backend>();
            b.set_acc_online(false);
            b.set_acc_busy(false);
            // asked again once the service is back (its state shows the page again)
            MODELS_FOR.set(-1);
            b.set_acc_models_busy(false);
        });
        std::thread::sleep(Duration::from_secs(2));
    });
}
