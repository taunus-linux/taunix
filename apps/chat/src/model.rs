//! Who answers: Claude or Ollama when set up, else the model on the device (download, start).
use crate::{online, voice, Chat, ChatWindow, ONLINE, SERVER};
use slint::ComponentHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use taunus_i18n::t;
use taunus_llm as llm;

/// Model state shown in the UI: "missing" (offer the download), "loading", "ready", "error".
fn set_state(ui: &ChatWindow, state: &str, detail: &str) {
    let c = ui.global::<Chat>();
    c.set_model_state(state.into());
    c.set_model_detail(detail.into());
}

/// Claude or Ollama when set up and allowed, else the model on the device.
pub fn start(ui: &ChatWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let online = online::assistant();
        ONLINE.store(online.is_some(), Ordering::Relaxed);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.global::<Chat>().set_online(online.is_some());
            if let Some(name) = online {
                ui.global::<Chat>().set_model_name(name.into());
                set_state(&ui, "ready", "");
            } else {
                start_local(&ui);
            }
        });
    });
}

fn start_local(ui: &ChatWindow) {
    let Some(model) = llm::installed() else {
        let m = &llm::MODELS[0];
        set_state(
            ui,
            "missing",
            &t!("chat.model-size", m.name, format!("{:.1}", m.size as f64 / 1e9)),
        );
        return;
    };
    ui.global::<Chat>().set_model_name(model.name.into());
    set_state(ui, "loading", model.name);
    voice::report("loading");
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let r = llm::start_ready(model, "taunus-chat");
        let ok = r.is_ok();
        let err = r.as_ref().err().cloned().unwrap_or_default();
        if let Ok(s) = r {
            *SERVER.lock().unwrap() = Some(s);
        }
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if ok {
                set_state(&ui, "ready", "");
                // speech recognition makes room while the model is in memory
                voice::report("ready");
            } else {
                set_state(&ui, "error", &err);
            }
        });
    });
}

pub fn download(ui: &ChatWindow, stop: Arc<AtomicBool>) {
    let c = ui.global::<Chat>();
    if c.get_model_state() == "downloading" {
        return;
    }
    let m = &llm::MODELS[0];
    set_state(ui, "downloading", m.name);
    c.set_progress(0.0);
    stop.store(false, Ordering::Relaxed);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let w = weak.clone();
        let r = llm::download(m, &stop, move |p| {
            let _ = w.upgrade_in_event_loop(move |ui| ui.global::<Chat>().set_progress(p));
        });
        let _ = weak.upgrade_in_event_loop(move |ui| match r {
            Ok(()) => start_local(&ui),
            Err(e) => set_state(&ui, "error", &t!("chat.download-failed", e)),
        });
    });
}
