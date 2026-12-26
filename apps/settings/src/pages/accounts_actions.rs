//! What the Accounts pages ask for, turned into requests to the service.
use super::accounts::{self, DETAIL, PENDING};
use super::accounts_ollama::MODELS_FOR;
use super::accounts_service::send;
use super::accounts_web::stop_web;
use crate::report::save_setting;
use crate::{Backend, SettingsWindow};
use serde_json::json;
use slint::{ComponentHandle, Model, SharedString};

pub fn connect(ui: &SettingsWindow) {
    connect_add(ui);
    connect_detail(ui);
    connect_back(ui);
}

/// Adding an account.
fn connect_add(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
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
        let add = json!({
            "kind": kind.as_str(),
            "name": name.as_str(),
            "url": url.as_str(),
            "user": user.as_str(),
            "secret": secret.as_str(),
        });
        send(json!({"rid": rid, "add": add}));
    });
}

/// One account's page.
fn connect_detail(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    b.on_acc_open(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        DETAIL.set(id as i64);
        // the server's models may have changed since
        MODELS_FOR.set(-1);
        ui.global::<Backend>().set_acc_view("detail".into());
        accounts::show_detail(&ui);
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
        save_setting("assistant_backend", kind.as_str());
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
}

fn connect_back(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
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
