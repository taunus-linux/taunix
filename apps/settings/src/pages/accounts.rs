//! Accounts: talks to taunus-accountsd (JSON lines on its socket); the page only shows the
//! service's state and sends requests. Secrets go straight to the service and are never shown.
use super::accounts_ollama::{load_models, models_arrived, MODELS_FOR, MODELS_RID};
use super::accounts_web::{start_web, stop_web};
use crate::{AccountRow, Backend, CalRow, SettingsWindow};
use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use taunus_i18n::{t, tn};

thread_local! {
    static CONN: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
    static STATE: RefCell<Value> = const { RefCell::new(Value::Null) };
    static DETAIL: Cell<i64> = const { Cell::new(-1) };
    static PENDING: Cell<u64> = const { Cell::new(0) };
}

fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-accountsd.sock")
}

pub(super) fn send(v: Value) {
    CONN.with(|c| {
        if let Some(s) = c.borrow_mut().as_mut() {
            let _ = s.write_all(format!("{v}\n").as_bytes());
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
    if let Ok(mut child) = c.spawn() {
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

pub fn kind_title(k: &str) -> String {
    match k {
        "icloud" => "iCloud".into(),
        "google" => "Google".into(),
        "microsoft" => "Microsoft".into(),
        "caldav" => t!("accounts.calendar-server"),
        "ics" => t!("accounts.calendar-link"),
        "homeassistant" => "Home Assistant".into(),
        "claude" => "Claude".into(),
        "ollama" => "Ollama".into(),
        other => other.into(),
    }
}

fn color(s: &str) -> slint::Color {
    let h = s.trim_start_matches('#');
    match (h.len(), u32::from_str_radix(h.get(..6).unwrap_or(""), 16)) {
        (6.., Ok(v)) => slint::Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8),
        _ => slint::Color::from_rgb_u8(0xff, 0x7a, 0x8a),
    }
}

fn row(a: &Value) -> AccountRow {
    let kind = a["kind"].as_str().unwrap_or("");
    let status = a["status"].as_str().unwrap_or("");
    let cals = a["calendars"]
        .as_array()
        .map(|c| c.iter().filter(|c| c["on"] == true).count())
        .unwrap_or(0);
    let sub = if !status.is_empty() {
        status.to_string()
    } else if a["services"].as_array().map(|s| s.iter().any(|x| x == "calendar")).unwrap_or(false) {
        format!("{} · {}", kind_title(kind), tn!("accounts.calendar-count", cals))
    } else {
        kind_title(kind)
    };
    AccountRow {
        id: a["id"].as_i64().unwrap_or(0) as i32,
        title: a["name"].as_str().unwrap_or("").into(),
        subtitle: sub.into(),
        kind: kind.into(),
        error: !status.is_empty(),
    }
}

fn ago(ms: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let m = (now - ms) / 60_000;
    match m {
        _ if ms <= 0 => t!("accounts.synced-never"),
        0 => t!("accounts.synced-now"),
        1..=59 => t!("accounts.synced-min", m),
        _ => t!("accounts.synced-hours", m / 60),
    }
}

fn show_detail(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let id = DETAIL.get();
    let acc = STATE.with(|s| {
        s.borrow()["accounts"]
            .as_array()
            .and_then(|l| l.iter().find(|a| a["id"].as_i64() == Some(id)).cloned())
    });
    let Some(a) = acc else {
        if b.get_acc_view() == "detail" {
            b.set_acc_view("".into());
        }
        return;
    };
    b.set_acc_detail(row(&a));
    b.set_acc_detail_model(a["model"].as_str().unwrap_or("").into());
    if a["kind"] == "ollama" && MODELS_FOR.get() != id {
        load_models(&b, id);
    }
    let status = a["status"].as_str().unwrap_or("");
    let info = if !status.is_empty() {
        status.to_string()
    } else if a["calendars"].as_array().is_some_and(|c| !c.is_empty()) {
        ago(a["synced_ms"].as_i64().unwrap_or(0))
    } else {
        match a["kind"].as_str() {
            Some("homeassistant") => t!("accounts.connected-to", a["url"].as_str().unwrap_or("")),
            Some("ollama") => {
                let url = a["url"].as_str().unwrap_or("");
                let at = if url == "auto" {
                    t!("accounts.ollama-this-computer")
                } else {
                    url.to_string()
                };
                t!("accounts.ollama-info", at, a["model"].as_str().unwrap_or(""))
            }
            _ => String::new(),
        }
    };
    b.set_acc_detail_info(info.into());
    let cals: Vec<CalRow> = a["calendars"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| CalRow {
            id: c["id"].as_str().unwrap_or("").into(),
            name: c["name"].as_str().unwrap_or("").into(),
            color: color(c["color"].as_str().unwrap_or("")).into(),
            on: c["on"] == true,
        })
        .collect();
    b.set_acc_cals(ModelRc::new(VecModel::from(cals)));
}

fn apply_state(ui: &SettingsWindow, st: Value) {
    let b = ui.global::<Backend>();
    let accounts = st["accounts"].as_array().cloned().unwrap_or_default();
    b.set_acc_rows(ModelRc::new(VecModel::from(accounts.iter().map(row).collect::<Vec<_>>())));
    b.set_acc_syncing(st["syncing"] == true);
    b.set_acc_ms_ready(st["microsoft_ready"] == true);
    b.set_acc_assistant(st["assistant"].as_str().unwrap_or("").into());
    let login = &st["login"];
    let view = b.get_acc_view();
    let kind = login["kind"].as_str().unwrap_or("");
    if !login.is_null() && (view == "microsoft" || view == "google") && view == kind {
        let stage = login["stage"].as_str().unwrap_or("");
        b.set_acc_login_stage(stage.into());
        b.set_acc_ms_code(login["code"].as_str().unwrap_or("").into());
        b.set_acc_ms_url(login["url"].as_str().unwrap_or("").trim_start_matches("https://").into());
        match stage {
            "browser" if kind == "google" => start_web(ui, login["url"].as_str().unwrap_or("")),
            "error" => {
                stop_web(ui);
                b.set_acc_error(
                    login["error"]
                        .as_str()
                        .map_or_else(|| t!("accounts.sign-in-failed"), str::to_string)
                        .into(),
                );
            }
            "done" => {
                stop_web(ui);
                send(json!({"login":"cancel"}));
                b.set_acc_view("".into());
            }
            _ => {}
        }
    }
    STATE.with(|s| *s.borrow_mut() = st);
    show_detail(ui);
}

fn message(ui: &SettingsWindow, v: Value) {
    let b = ui.global::<Backend>();
    if v.get("accounts").is_some() {
        apply_state(ui, v);
        return;
    }
    if MODELS_FOR.get() >= 0 && v["reply"].as_u64() == Some(MODELS_RID + MODELS_FOR.get() as u64) {
        models_arrived(&b, &v);
        return;
    }
    if v["reply"].as_u64() == Some(PENDING.get()) && PENDING.get() != 0 {
        PENDING.set(0);
        b.set_acc_busy(false);
        if let Some(e) = v["error"].as_str() {
            b.set_acc_error(e.into());
        } else if let Some(id) = v["added"].as_i64() {
            b.set_acc_error("".into());
            DETAIL.set(id);
            b.set_acc_view("detail".into());
            show_detail(ui);
        }
    }
}

pub fn opened(ui: &SettingsWindow) {
    send(json!({"state": true, "rid": 0}));
    show_detail(ui);
}

pub fn connect(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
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
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let _ = weak.upgrade_in_event_loop(move |ui| message(&ui, v));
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

    b.set_acc_google(!cfg!(feature = "no-google"));
    let weak = ui.as_weak();
    b.on_acc_choose(move |kind| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        b.set_acc_kind(kind.clone());
        b.set_acc_error("".into());
        if kind == "microsoft" {
            b.set_acc_login_stage(if b.get_acc_ms_ready() { "starting".into() } else { "".into() });
            b.set_acc_view("microsoft".into());
            if b.get_acc_ms_ready() {
                send(json!({"login": "microsoft"}));
            }
        } else if kind == "google" {
            stop_web(&ui);
            b.set_acc_login_stage("starting".into());
            b.set_acc_view("google".into());
            send(json!({"login": "google"}));
        } else {
            b.set_acc_view("form".into());
        }
    });
    let weak = ui.as_weak();
    b.on_acc_submit(move |name, url, user, secret| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        let rid = PENDING.get().max(1000) + 1;
        PENDING.set(rid);
        b.set_acc_busy(true);
        b.set_acc_error("".into());
        let kind: SharedString = b.get_acc_kind();
        send(json!({"rid": rid, "add": {"kind": kind.as_str(), "name": name.as_str(), "url": url.as_str(), "user": user.as_str(), "secret": secret.as_str()}}));
    });
    let weak = ui.as_weak();
    b.on_acc_open(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        DETAIL.set(id as i64);
        // the server's models may have changed since
        MODELS_FOR.set(-1);
        ui.global::<Backend>().set_acc_view("detail".into());
        show_detail(&ui);
    });
    let weak = ui.as_weak();
    b.on_acc_remove(move |id| {
        send(json!({"remove": id}));
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_acc_view("".into());
        }
    });
    let weak = ui.as_weak();
    b.on_acc_cal(move |id, cal, on| {
        send(json!({"calendar": {"account": id, "cal": cal.as_str(), "on": on}}));
        // shown at once; the service's next state confirms it
        if let Some(ui) = weak.upgrade() {
            let cals = ui.global::<Backend>().get_acc_cals();
            for i in 0..cals.row_count() {
                if let Some(mut c) = cals.row_data(i) {
                    if c.id == cal {
                        c.on = on;
                        cals.set_row_data(i, c);
                    }
                }
            }
        }
    });
    b.on_acc_sync(|| send(json!({"sync": true})));
    b.set_acc_debug(taunus_core::DEBUG_BUILD);
    let weak = ui.as_weak();
    b.on_acc_set_model(move |m| {
        // shown at once; the service's next state confirms it
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_acc_detail_model(m.clone());
        }
        send(json!({"set_model": {"account": DETAIL.get(), "model": m.as_str()}}));
    });
    let weak = ui.as_weak();
    b.on_acc_set_assistant(move |kind| {
        let _ = taunus_core::settings::Settings::save([(
            "assistant_backend".to_string(),
            json!(kind.as_str()),
        )]);
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_acc_assistant(if kind == "local" {
                "".into()
            } else {
                kind
            });
        }
        // the service works out the assistant again
        send(json!({"state": true, "rid": 0}));
    });
    let weak = ui.as_weak();
    b.on_acc_back(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        let view = b.get_acc_view();
        if view == "microsoft" || view == "google" {
            send(json!({"login": "cancel"}));
            stop_web(&ui);
        }
        PENDING.set(0);
        b.set_acc_busy(false);
        b.set_acc_error("".into());
        b.set_acc_login_stage("".into());
        b.set_acc_view(if view == "form" || view == "microsoft" || view == "google" {
            "add".into()
        } else {
            "".into()
        });
    });
}
