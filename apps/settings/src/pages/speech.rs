//! Display › Speech recognition: the languages taunus-voice understands. It has the models and does the downloads
//! (they go on when Settings closes); this page talks to it over its socket while open and shows what it says.
use crate::{Backend, SettingsWindow, SpeechRow};
use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use taunus_core::settings::Settings;
use taunus_i18n::t;
use taunus_speech as sp;

thread_local! {
    /// the connection to taunus-voice (its reader thread updates the page)
    static CONN: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
}

pub fn connect(ui: &SettingsWindow) {
    summary(ui);
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    b.on_speech_open(move || {
        if let Some(ui) = weak.upgrade() {
            ask(&ui, json!({ "speech": "list" }));
        }
    });
    let weak = ui.as_weak();
    b.on_speech_download(move |c| send(&weak, json!({ "speech_download": c.as_str() })));
    let weak = ui.as_weak();
    b.on_speech_cancel(move |c| send(&weak, json!({ "speech_cancel": c.as_str() })));
    let weak = ui.as_weak();
    b.on_speech_remove(move |c| send(&weak, json!({ "speech_remove": c.as_str() })));
    let weak = ui.as_weak();
    b.on_speech_active(move |c, on| send(&weak, json!({ "speech_active": c.as_str(), "on": on })));
    let weak = ui.as_weak();
    b.on_speech_speak_set(move |on| send(&weak, json!({ "speak_answers": on })));
}

fn send(weak: &slint::Weak<SettingsWindow>, msg: Value) {
    if let Some(ui) = weak.upgrade() {
        ask(&ui, msg);
    }
}

/// Sends one request (connecting first if need be). No taunus-voice: the page says so.
fn ask(ui: &SettingsWindow, msg: Value) {
    let line = format!("{msg}\n");
    let sent = CONN.with(|c| {
        let mut c = c.borrow_mut();
        if c.as_mut().is_some_and(|s| s.write_all(line.as_bytes()).is_ok()) {
            return true;
        }
        *c = open(ui);
        c.as_mut().is_some_and(|s| s.write_all(line.as_bytes()).is_ok())
    });
    ui.global::<Backend>().set_speech_unavailable(!sent);
}

fn open(ui: &SettingsWindow) -> Option<UnixStream> {
    let s = UnixStream::connect(taunus_core::paths::runtime_dir().join("taunus-voice.sock")).ok()?;
    let r = s.try_clone().ok()?;
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines() {
            let Ok(line) = line else { break };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v.get("speech").is_some() {
                let _ = weak.upgrade_in_event_loop(move |ui| show(&ui, &v["speech"]));
            }
        }
        // taunus-voice went away (restarted): the next request connects again
        let _ = weak.upgrade_in_event_loop(|ui| {
            CONN.with(|c| *c.borrow_mut() = None);
            ui.global::<Backend>().set_speech_unavailable(true);
        });
    });
    Some(s)
}

/// On the device (installed), to download, removable (installed, not in use); how many are in use.
fn rows(state: &Value) -> (Vec<SpeechRow>, Vec<SpeechRow>, Vec<SpeechRow>, i32) {
    let all: Vec<SpeechRow> = state["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| SpeechRow {
            code: m["code"].as_str().unwrap_or("").into(),
            name: m["name"].as_str().unwrap_or("").into(),
            size: format!("{} MB", m["mb"].as_u64().unwrap_or(0)).into(),
            installed: m["installed"].as_bool().unwrap_or(false),
            active: m["active"].as_bool().unwrap_or(false),
            percent: m["percent"].as_i64().unwrap_or(-1) as i32,
            error: m["error"].as_str().unwrap_or("").into(),
        })
        .collect();
    let on: Vec<_> = all.iter().filter(|r| r.installed).cloned().collect();
    let more = all.iter().filter(|r| !r.installed).cloned().collect();
    let spare = on.iter().filter(|r| !r.active).cloned().collect();
    let in_use = on.iter().filter(|r| r.active).count() as i32;
    (on, more, spare, in_use)
}

fn show(ui: &SettingsWindow, state: &Value) {
    let (on, more, spare, in_use) = rows(state);
    let b = ui.global::<Backend>();
    b.set_speech_unavailable(false);
    b.set_speech_speak(state["speak"].as_bool().unwrap_or(true));
    b.set_speech_max(state["max"].as_i64().unwrap_or(sp::MAX_ACTIVE as i64) as i32);
    b.set_speech_in_use(in_use);
    b.set_speech_summary(names(on.iter().filter(|r| r.active).map(|r| r.name.to_string())).into());
    b.set_speech_on(ModelRc::new(VecModel::from(on)));
    b.set_speech_more(ModelRc::new(VecModel::from(more)));
    b.set_speech_spare(ModelRc::new(VecModel::from(spare)));
}

/// The Display page's row: the languages in use (from the files, without asking taunus-voice).
pub fn summary(ui: &SettingsWindow) {
    let active = sp::active(&sp::dir(), &sp::chosen(&Settings::load()), &taunus_i18n::current());
    let s = names(active.iter().filter_map(|c| sp::find(c)).map(|m| m.name.to_string()));
    let b = ui.global::<Backend>();
    b.set_speech_summary(s.into());
    b.set_speech_speak(sp::speak_answers(&Settings::load()));
}

fn names(n: impl Iterator<Item = String>) -> String {
    let v: Vec<String> = n.collect();
    if v.is_empty() {
        t!("speech.none")
    } else {
        v.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_split() {
        let st = json!({"max": 2, "models": [
            {"code": "de", "name": "Deutsch", "mb": 46, "installed": true, "active": true, "percent": -1, "error": ""},
            {"code": "en", "name": "English", "mb": 41, "installed": true, "active": false, "percent": -1, "error": ""},
            {"code": "fr", "name": "Français", "mb": 42, "installed": false, "active": false, "percent": 30, "error": ""},
        ]});
        let (on, more, spare, n) = rows(&st);
        assert_eq!((on.len(), more.len(), spare.len(), n), (2, 1, 1, 1));
        assert_eq!(spare[0].code, "en");
        assert_eq!((more[0].percent, more[0].size.as_str()), (30, "42 MB"));
    }
}
