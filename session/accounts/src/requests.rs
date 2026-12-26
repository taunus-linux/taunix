//! A client's request line.
use crate::Daemon;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use taunus_accounts::*;

/// The account of an `add` request, before it is checked.
fn new_account(a: &Value) -> Result<Account, serde_json::Error> {
    let text = |k: &str| a[k].as_str().unwrap_or("");
    serde_json::from_value(json!({
        "id": 0,
        "kind": a["kind"],
        "name": text("name"),
        "url": text("url"),
        "user": text("user").trim(),
        "secret": text("secret").trim(),
        "model": text("model"),
    }))
}

impl Daemon {
    pub(crate) fn handle(&mut self, cid: u64, req: Value) {
        if let Some(a) = req.get("add") {
            match new_account(a) {
                Ok(acc) => self.check(cid, req.clone(), acc),
                Err(e) => self.reply(cid, &req, json!({"error": e.to_string()})),
            }
        } else if let Some(id) = req.get("models").and_then(|v| v.as_u64()) {
            self.ollama_models(cid, req.clone(), id);
        } else if let Some(m) = req.get("set_model") {
            self.set_model(m["account"].as_u64().unwrap_or(0), m["model"].as_str().unwrap_or(""));
        } else if let Some(id) = req.get("remove").and_then(|v| v.as_u64()) {
            self.remove(id);
        } else if let Some(c) = req.get("calendar") {
            self.switch_calendar(c);
        } else if req.get("sync").is_some() {
            self.sync();
        } else if let Some(r) = req.get("events") {
            self.send_events(cid, &req, r);
        } else if let Some(l) = req.get("login").and_then(|v| v.as_str()) {
            self.login_request(l);
        } else if let Some(q) = req.get("ask").and_then(|v| v.as_str()) {
            self.ask(cid, req.clone(), q.to_string());
        } else if req.get("forget").is_some() {
            self.history.clear();
        } else if req.get("state").is_some() {
            let st = self.state();
            self.reply(cid, &req, st);
        }
    }

    fn remove(&mut self, id: u64) {
        let is_auto = |a: &Account| a.id == id && a.kind == "ollama" && a.url == ollama::AUTO;
        if self.store.accounts.iter().any(is_auto) {
            self.store.ollama_auto_off = true;
        }
        self.store.accounts.retain(|a| a.id != id);
        self.events.retain(|e| e.account != id);
        self.store.save();
        self.save_cache();
        self.changed();
        self.broadcast(&json!({"events_changed": true}));
    }

    /// `{"account":id,"cal":id,"on":bool}`: shows or hides one calendar.
    fn switch_calendar(&mut self, c: &Value) {
        let id = c["account"].as_u64().unwrap_or(0);
        let cal = c["cal"].as_str().unwrap_or("");
        let on = c["on"].as_bool().unwrap_or(true);
        let Some(a) = self.store.get(id) else { return };
        if let Some(x) = a.calendars.iter_mut().find(|x| x.id == cal) {
            x.on = on;
        }
        if !on {
            self.events.retain(|e| !(e.account == id && e.cal == cal));
            self.broadcast(&json!({"events_changed": true}));
        }
        self.store.save();
        self.changed();
        if on {
            self.sync();
        }
    }

    fn send_events(&mut self, cid: u64, req: &Value, range: &Value) {
        let from = range["from"].as_i64().unwrap_or(0);
        let to = range["to"].as_i64().unwrap_or(i64::MAX);
        let ev: Vec<&Event> =
            self.events.iter().filter(|e| e.start_ms < to && e.end_ms > from).collect();
        let v = json!({"events": ev});
        self.reply(cid, req, v);
    }

    fn login_request(&mut self, kind: &str) {
        match kind {
            "microsoft" => self.login_start(),
            "google" => self.google_login_start(),
            _ => {
                self.login_gen.fetch_add(1, Ordering::SeqCst);
                self.login = Value::Null;
                self.changed();
            }
        }
    }
}
