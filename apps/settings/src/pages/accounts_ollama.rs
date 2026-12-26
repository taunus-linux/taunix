//! Accounts › Ollama: the server's models to choose from.
use super::accounts_service::send;
use crate::{Backend, ModelRow};
use serde_json::{json, Value};
use slint::{ModelRc, VecModel};
use std::cell::Cell;

thread_local! {
    /// the Ollama account whose models are shown
    pub static MODELS_FOR: Cell<i64> = const { Cell::new(-1) };
}

/// Rids of `{"models"}` requests: the account id + this.
pub const MODELS_RID: u64 = 1 << 40;

pub fn load_models(b: &Backend, id: i64) {
    MODELS_FOR.set(id);
    b.set_acc_models(ModelRc::default());
    b.set_acc_models_error("".into());
    b.set_acc_models_busy(true);
    send(json!({"models": id, "rid": MODELS_RID + id as u64}));
}

pub fn models_arrived(b: &Backend, v: &Value) {
    b.set_acc_models_busy(false);
    b.set_acc_models_error(v["error"].as_str().unwrap_or("").into());
    let rows: Vec<ModelRow> = v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| ModelRow {
            name: m["name"].as_str().unwrap_or("").into(),
            tools: m["tools"] == true,
        })
        .collect();
    b.set_acc_models(ModelRc::new(VecModel::from(rows)));
}
