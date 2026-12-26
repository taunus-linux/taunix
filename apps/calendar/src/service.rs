//! The link to taunus-accountsd: start it, ask for events, take in what it sends.
use crate::state::{parse_events, ST};
use crate::view::{now_ms, render};
use crate::CalendarWindow;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use taunus_i18n::t;

thread_local! {
    static CONN: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
}

fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-accountsd.sock")
}

pub fn send(v: serde_json::Value) {
    CONN.with(|c| {
        if let Some(s) = c.borrow_mut().as_mut() {
            if let Err(e) = s.write_all(format!("{v}\n").as_bytes()) {
                eprintln!("calendar: sending to accountsd: {e}");
            }
        }
    });
}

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
    match c.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => eprintln!("calendar: starting taunus-accountsd: {e}"),
    }
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(s) = UnixStream::connect(socket()) {
            return Some(s);
        }
    }
    None
}

fn ago(ms: i64) -> String {
    let m = (now_ms() - ms) / 60_000;
    match m {
        _ if ms <= 0 => String::new(),
        0 => t!("calendar.synced-now"),
        1..=59 => t!("calendar.synced-min", m),
        _ => t!("calendar.synced-hours", m / 60),
    }
}

pub fn message(ui: &CalendarWindow, v: serde_json::Value) {
    if let Some(acc) = v["accounts"].as_array() {
        let cal: Vec<&serde_json::Value> = acc
            .iter()
            .filter(|a| a["services"].as_array().is_some_and(|s| s.iter().any(|x| x == "calendar")))
            .collect();
        let problem = cal.iter().find_map(|a| {
            a["status"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| format!("{}: {s}", a["name"].as_str().unwrap_or("")))
        });
        let synced = cal.iter().filter_map(|a| a["synced_ms"].as_i64()).max().unwrap_or(0);
        ST.with(|st| {
            let mut st = st.borrow_mut();
            st.has_accounts = !cal.is_empty();
            st.syncing = v["syncing"] == true;
            st.problem = !st.syncing && problem.is_some();
            st.status = if st.syncing {
                t!("calendar.syncing")
            } else {
                problem.unwrap_or_else(|| ago(synced))
            };
        });
        render(ui);
    } else if v.get("events_changed").is_some() {
        request_events();
    } else if let Some(evs) = v.get("events") {
        match parse_events(evs) {
            Ok(events) => {
                ST.with(|st| st.borrow_mut().events = events);
                render(ui);
            }
            // keep what is shown
            Err(e) => eprintln!("calendar: bad events from accountsd: {e}"),
        }
    }
}

fn set_online(ui: &CalendarWindow, on: bool) {
    if ST.with(|st| std::mem::replace(&mut st.borrow_mut().online, on)) != on {
        render(ui);
    }
}

fn request_events() {
    send(serde_json::json!({"events": {"from": 0, "to": i64::MAX}, "rid": 1}));
}

/// Keeps the connection up on a thread of its own, feeding the window.
pub fn connect(ui: &CalendarWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || loop {
        if let Some(s) = dial() {
            if let Ok(w) = s.try_clone() {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    CONN.with(|c| *c.borrow_mut() = Some(w));
                    set_online(&ui, true);
                    request_events();
                });
            }
            for line in BufReader::new(s).lines() {
                let Ok(line) = line else { break };
                let v = match serde_json::from_str::<serde_json::Value>(&line) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("calendar: bad line from accountsd: {e}");
                        continue;
                    }
                };
                let _ = weak.upgrade_in_event_loop(move |ui| message(&ui, v));
            }
        }
        let _ = weak.upgrade_in_event_loop(|ui| {
            CONN.with(|c| *c.borrow_mut() = None);
            set_online(&ui, false);
        });
        std::thread::sleep(Duration::from_secs(2));
    });
}
