use super::*;
use serde_json::{json, Value};
use taunus_companion_proto::api::Flow;
use taunus_companion_proto::error::reason;
use taunus_companion_proto::Code;
use taunus_core::settings::Settings;

#[test]
fn names_are_those_of_the_spec() {
    let spec =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/COMPANION.md"))
            .unwrap();
    let list =
        spec.split("**Settings names**").nth(1).unwrap().split("A change in the L").next().unwrap();
    for name in names() {
        assert!(list.contains(&format!("`{name}`")), "{name} is not in 1.8");
    }
}

#[test]
fn checks_and_stores() {
    let d = tempfile::tempdir().unwrap();
    let put = |name: &str, v: Value| store(d.path(), name, &v);
    assert_eq!(put("animations", json!(false)).unwrap().as_deref(), Some("animations off"));
    assert_eq!(put("font", json!("inter")).unwrap().as_deref(), Some("font"));
    assert_eq!(put("navigation", json!("home_button")).unwrap().as_deref(), Some("nav home"));
    assert!(put("wallpaper_collection", json!("no/such")).is_err());
    assert_eq!(
        put("wallpaper_collection", json!("")).unwrap().as_deref(),
        Some("wallpaper reload")
    );
    assert_eq!(put("wallpaper_mode", json!("color")).unwrap().as_deref(), Some("wallpaper reload"));
    for (name, v) in [
        ("banner_seconds", json!(8)),
        ("aod", json!(true)),
        ("aod_clock", json!("large")),
        ("aod_brightness", json!("Dim")),
        ("aod_from", json!("22:15")),
        ("aod_until", json!("6:00")),
        ("form_factor", json!("tv")),
        ("location", json!({"lat": 50.1, "lon": 8.6, "name": "F"})),
        ("browser_lock", json!(true)),
    ] {
        assert_eq!(put(name, v).unwrap(), None, "{name}");
    }
    let now = |name: &str| stored::value(&Settings::load_from(d.path()), name).unwrap();
    assert_eq!(
        (now("animations"), now("font"), now("banner_seconds")),
        (json!(false), json!("Inter"), json!(8))
    );
    assert_eq!(
        (now("aod_clock"), now("aod_brightness"), now("aod_from"), now("aod_until")),
        (json!("large"), json!("dim"), json!("22:15"), json!("06:00"))
    );
    assert_eq!(
        (now("browser_lock"), now("wallpaper_mode"), now("form_factor")),
        (json!(true), json!("color"), json!("tv"))
    );
    assert_eq!(now("location"), json!({"lat": 50.1, "lon": 8.6, "name": "F"}));
    put("location", Value::Null).unwrap();
    assert_eq!(now("location"), Value::Null);
}

#[test]
fn refuses_what_it_does_not_know() {
    let d = tempfile::tempdir().unwrap();
    for (name, v) in [
        ("lock_screen_off", json!(false)),
        ("developer", json!(true)),
        ("aod", json!("on")),
        ("banner_seconds", json!(4)),
        ("font", json!("Comic Sans")),
        ("aod_from", json!("24:00")),
        ("aod_until", json!(600)),
        ("location", json!({"lat": 100, "lon": 0})),
    ] {
        assert!(store(d.path(), name, &v).is_err(), "{name}");
    }
    assert!(!Settings::file(d.path()).exists());
}

#[test]
fn the_passcode_direction_is_a_flow() {
    let on = json!(true);
    let off = json!(false);
    assert_eq!(needs_flow("developer", &on), Some(Flow::Developer));
    assert_eq!(needs_flow("developer", &off), None);
    assert_eq!(needs_flow("rooted_debugging", &on), Some(Flow::Rooted));
    assert_eq!(needs_flow("browser_lock", &off), Some(Flow::BrowserUnlock));
    assert_eq!(needs_flow("browser_lock", &on), None);
    assert_eq!(needs_flow("aod_no_lock", &on), Some(Flow::AodNoLock));
    let e = set("browser_lock", &off).unwrap_err();
    assert_eq!(
        (e.code, e.reason.as_deref(), e.text.as_str()),
        (Code::Forbidden, Some(reason::NEEDS_FLOW), "browser_unlock")
    );
}
