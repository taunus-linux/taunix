//! The methods answered here, by name.
use crate::State;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use taunus_companion_ipc::Request;
use taunus_companion_proto::api::{Get, Schema, Setting, Subscribe, Values};
use taunus_companion_proto::Error;
use taunus_settings_api as settings;

pub fn params<T: DeserializeOwned>(p: Value) -> Result<T, Error> {
    // `p` may be left out when empty
    let p = if p.is_null() { json!({}) } else { p };
    serde_json::from_value(p).map_err(|e| Error::invalid(e.to_string()))
}

pub fn ok(v: impl Serialize) -> Result<Value, Error> {
    serde_json::to_value(v).map_err(|e| Error::failed(e.to_string()))
}

/// A command to the shell (its control socket).
pub fn shell(command: &str) -> Result<Value, Error> {
    if taunus_core::control::send(command) {
        Ok(json!({}))
    } else {
        Err(Error::failed("the shell does not answer"))
    }
}

fn settings_call(state: &Arc<Mutex<State>>, r: &Request) -> Result<Value, Error> {
    let p = r.p.clone();
    match r.m.as_str() {
        "settings.schema" => ok(Schema { settings: settings::schema() }),
        "settings.get" => {
            let get: Get = params(p)?;
            let names: Vec<String> = if get.names.is_empty() {
                settings::names().map(str::to_string).collect()
            } else {
                get.names
            };
            let values =
                names.into_iter().filter_map(|n| settings::get(&n).map(|v| (n, v))).collect();
            ok(Values { values })
        }
        "settings.set" => {
            let s: Setting = params(p)?;
            settings::set(&s.name, &s.value)?;
            if s.name == "wifi" && s.value == json!(false) {
                crate::net::guard_wifi_off(state.clone(), r);
            }
            Ok(json!({}))
        }
        _ => Err(Error::unsupported("unknown method")),
    }
}

pub fn call(state: &Arc<Mutex<State>>, r: &Request) -> Result<Value, Error> {
    let p = r.p.clone();
    match r.m.split_once('.').map_or(r.m.as_str(), |(group, _)| group) {
        "audio" if r.m == "audio.get" => ok(settings::audio::get()?),
        "audio" => ok(settings::audio::set(params(p)?)?),
        "wifi" | "bt" => {
            if matches!(r.m.as_str(), "wifi.scan" | "wifi.join") {
                state.lock().unwrap().subs.add(r.conn, "wifi");
            }
            crate::net::call(state.clone(), r)
        }
        "subscribe" => {
            let s: Subscribe = params(p)?;
            state.lock().unwrap().subs.set(r.conn, &s.topics);
            Ok(json!({}))
        }
        "settings" => settings_call(state, r),
        "files" => crate::files::call(&r.m, p),
        "accounts" | "speech" => crate::services::call(&r.m, p),
        "setup" => crate::setup::call(&r.m, p),
        "status" | "system" | "update" | "developer" => crate::system::call(&r.m, p),
        _ => Err(Error::unsupported("not on this device yet")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taunus_companion_proto::Role;

    fn ask(m: &str, p: Value) -> Result<Value, Error> {
        let r = Request {
            conn: 1,
            id: Some(1),
            role: Role::Companion,
            bluetooth: true,
            m: m.into(),
            p,
        };
        call(&Arc::default(), &r)
    }

    #[test]
    fn unknown_and_bad() {
        assert!(ask("nope", json!({})).is_err());
        assert!(ask("audio.set", json!({"volume": "loud"})).is_err());
        assert!(ask("settings.set", json!({"name": "passcode", "value": 1})).is_err());
        assert!(ask("subscribe", json!({"topics": ["wifi"]})).is_ok());
        assert!(
            ask("settings.get", json!({"names": ["font"]})).unwrap()["values"]["font"].is_string()
        );
    }
}
