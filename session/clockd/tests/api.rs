//! api.toml (what the language bindings are generated from) says the same as the Rust types.
use std::collections::BTreeSet;
use taunus_clockd::*;

fn api() -> toml::Table {
    include_str!("../api.toml").parse().unwrap()
}

/// The wire keys api.toml lists for the type or event `name`.
fn keys(api: &toml::Table, section: &str, name: &str) -> BTreeSet<String> {
    let item = api[section]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("{name} is not in api.toml"));
    item["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_string())
        .collect()
}

fn keys_of<T: serde::Serialize>(v: &T) -> BTreeSet<String> {
    serde_json::to_value(v).unwrap().as_object().unwrap().keys().cloned().collect()
}

#[test]
fn types_have_the_listed_keys() {
    let api = api();
    let clock = Clock {
        timer: Some(Timer::default()),
        ringing: Some(Ring {
            kind: "alarm".into(),
            label: String::new(),
            ringtone: String::new(),
            since_ms: 0,
        }),
        ..Clock::default()
    };
    assert_eq!(keys_of(&Alarm::default()), keys(&api, "types", "Alarm"));
    assert_eq!(keys_of(&Timer::default()), keys(&api, "types", "Timer"));
    assert_eq!(keys_of(&Stopwatch::default()), keys(&api, "types", "Stopwatch"));
    assert_eq!(keys_of(&clock), keys(&api, "types", "Clock"));
    assert_eq!(keys_of(clock.ringing.as_ref().unwrap()), keys(&api, "types", "Ring"));
    assert_eq!(
        keys_of(&Snoozed { label: String::new(), at_ms: 0, ringtone: String::new() }),
        keys(&api, "types", "Snoozed")
    );
}

#[test]
fn state_event_has_the_listed_keys() {
    // what clockd sends after every change (clients.rs `send_state`)
    let line = serde_json::json!({ "clock": Clock::default(), "now": now_ms() });
    let got: BTreeSet<String> = line.as_object().unwrap().keys().cloned().collect();
    assert_eq!(got, keys(&api(), "events", "State"));
}
