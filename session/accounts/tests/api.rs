//! api.toml (what the language bindings are generated from) says the same as the Rust types.
use std::collections::BTreeSet;
use taunus_accounts::*;

fn api() -> toml::Table {
    include_str!("../api.toml").parse().unwrap()
}

/// The wire keys api.toml lists for a type, and which of them may be left out.
fn keys(api: &toml::Table, name: &str) -> BTreeSet<String> {
    let item = api["types"]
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

fn keys_of(v: &serde_json::Value) -> BTreeSet<String> {
    v.as_object().unwrap().keys().cloned().collect()
}

#[test]
fn account_as_clients_see_it() {
    // the optional ones (empty model, no secret) are left out by the daemon: the client's defaults
    // stand in
    let listed = keys(&api(), "Account");
    let got = keys_of(&Account::default().public());
    assert!(
        got.is_subset(&listed),
        "keys the daemon sends that api.toml does not list: {:?}",
        got.difference(&listed).collect::<Vec<_>>()
    );
    let always: BTreeSet<String> = listed
        .iter()
        .filter(|k| !["secret", "refresh", "model"].contains(&k.as_str()))
        .cloned()
        .collect();
    assert!(
        always.is_subset(&got),
        "keys api.toml lists that the daemon does not send: {:?}",
        always.difference(&got).collect::<Vec<_>>()
    );
    // a secret never reaches a client
    assert!(!listed.contains("secret") && !listed.contains("refresh"));
}

#[test]
fn calendar_and_event() {
    let api = api();
    assert_eq!(keys_of(&serde_json::to_value(Cal::default()).unwrap()), keys(&api, "Cal"));
    assert_eq!(
        keys_of(&serde_json::to_value(Event::default()).unwrap()),
        keys(&api, "CalendarEvent")
    );
}
