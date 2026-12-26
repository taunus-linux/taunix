//! `subscribe`: which phone wants which state, and telling it when that changes. Nothing broadcasts changes on the
//! device, so they are looked up, and only while somebody listens.
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use taunus_companion_ipc::{Sender, ToLink};

pub const TOPICS: [&str; 7] = ["settings", "wifi", "bt", "accounts", "speech", "update", "audio"];

/// connection → topic → what it was last told
#[derive(Default)]
pub struct Subscriptions(HashMap<u64, HashMap<&'static str, Option<Value>>>);

impl Subscriptions {
    /// The list replaces the earlier one; what stays is told again.
    pub fn set(&mut self, conn: u64, topics: &[String]) {
        let wanted =
            TOPICS.iter().filter(|t| topics.iter().any(|w| w == *t)).map(|t| (*t, None)).collect();
        self.0.insert(conn, wanted);
    }

    /// One more topic (a phone that asks for the networks wants to see them change).
    pub fn add(&mut self, conn: u64, topic: &'static str) {
        self.0.entry(conn).or_default().entry(topic).or_insert(None);
    }

    pub fn keep(&mut self, conns: &[u64]) {
        self.0.retain(|c, _| conns.contains(c));
    }

    pub fn wanted(&self) -> Vec<&'static str> {
        TOPICS.iter().copied().filter(|t| self.0.values().any(|w| w.contains_key(t))).collect()
    }

    /// The events due now that `topic` is `now`.
    pub fn changed(&mut self, topic: &str, now: &Value) -> Vec<(u64, &'static str, Value)> {
        let mut out = Vec::new();
        for (&conn, topics) in &mut self.0 {
            let Some(last) = topics.get_mut(topic) else { continue };
            if last.as_ref() == Some(now) {
                continue;
            }
            match topic {
                "settings" => {
                    // one event for each setting that changed
                    let empty = Map::new();
                    let before = last.as_ref().and_then(Value::as_object).unwrap_or(&empty);
                    for (name, value) in now.as_object().into_iter().flatten() {
                        if before.get(name) != Some(value) {
                            out.push((
                                conn,
                                "settings.changed",
                                json!({"name": name, "value": value}),
                            ));
                        }
                    }
                }
                "audio" => out.push((conn, "audio.changed", now.clone())),
                "wifi" => out.push((conn, "wifi.state", now.clone())),
                "bt" => out.push((conn, "bt.state", now.clone())),
                "accounts" => out.push((conn, "accounts.state", now.clone())),
                "speech" => out.push((conn, "speech.state", now.clone())),
                "update" => out.push((conn, "update.state", now.clone())),
                _ => {}
            }
            *last = Some(now.clone());
        }
        out
    }
}

/// Settings that cost a D-Bus call each: looked at less often.
const SLOW: [&str; 5] = ["wifi", "bluetooth", "quick_share", "rooted_debugging", "refresh_rate"];

fn settings(round: u32, known: &mut Map<String, Value>) -> Value {
    for name in taunus_settings_api::names() {
        if round % 5 == 0 || !SLOW.contains(&name) || !known.contains_key(name) {
            // volume and mute come from one look each
            if let Some(v) = taunus_settings_api::get(name) {
                known.insert(name.to_string(), v);
            }
        }
    }
    Value::Object(known.clone())
}

fn look(topic: &str, round: u32, known: &mut Map<String, Value>) -> Option<Value> {
    let v = match topic {
        "settings" => return Some(settings(round, known)),
        "wifi" => serde_json::to_value(crate::net::wifi_state()),
        "bt" => serde_json::to_value(crate::net::bt_state()),
        "accounts" => serde_json::to_value(crate::services::accounts().ok()?),
        "speech" => serde_json::to_value(crate::services::speech().ok()?),
        "update" => serde_json::to_value(crate::system::update("status").ok()?),
        "audio" => serde_json::to_value(taunus_settings_api::audio::get().ok()?),
        _ => return None,
    };
    v.ok()
}

/// One round (once a second).
pub fn tell(
    tx: &Sender,
    subs: &std::sync::Mutex<crate::State>,
    round: u32,
    known: &mut Map<String, Value>,
) {
    let wanted = subs.lock().unwrap().subs.wanted();
    for topic in wanted {
        let Some(now) = look(topic, round, known) else { continue };
        let events = subs.lock().unwrap().subs.changed(topic, &now);
        for (conn, name, p) in events {
            let _ = tx.send(&ToLink::Event { name: name.into(), p, conn: Some(conn) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn told_once_and_on_change() {
        let mut s = Subscriptions::default();
        s.set(1, &["settings".into(), "nope".into()]);
        s.add(2, "wifi");
        assert_eq!(s.wanted(), ["settings", "wifi"]);
        let first = s.changed("settings", &json!({"a": 1, "b": 2}));
        assert_eq!(first.len(), 2);
        assert!(s.changed("settings", &json!({"a": 1, "b": 2})).is_empty());
        assert_eq!(
            s.changed("settings", &json!({"a": 1, "b": 3})),
            [(1, "settings.changed", json!({"name": "b", "value": 3}))]
        );
        assert_eq!(s.changed("wifi", &json!({})), [(2, "wifi.state", json!({}))]);
        // subscribing again tells again
        s.set(1, &["settings".into()]);
        assert_eq!(s.changed("settings", &json!({"a": 1})).len(), 1);
        s.keep(&[2]);
        assert_eq!(s.wanted(), ["wifi"]);
    }
}
