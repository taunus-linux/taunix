//! The settings a skill with `"settings": true` may read and change (`taunus/settings.get` /
//! `.set`): this list and nothing else. Nothing that guards the device (passcode, lock, developer
//! options) is on it. What each is and how it is changed is libs/platform/settings-api, shared with
//! the companion app.
use serde_json::{json, Map, Value};
use std::time::Duration;
use taunus_net::radio::{self, Radio};
use taunus_settings_api as api;

const ALLOWED: [&str; 18] = [
    "wifi",
    "bluetooth",
    "casting_bluetooth",
    "casting_airplay",
    "casting_spotify",
    "adaptive_brightness",
    "animations",
    "aod",
    "aod_date",
    "aod_wallpaper",
    "aod_schedule",
    "text_size",
    "font",
    "banner_seconds",
    "aod_clock",
    "aod_brightness",
    "aod_from",
    "aod_until",
];
/// The assistant that switched Wi-Fi off may be online: time to tell the user first.
const WIFI_OFF_AFTER: Duration = Duration::from_secs(8);

/// Casting receivers that are not on this device (or this build) are neither shown nor switched.
/// (Skills may set what is stored but not followed yet.)
fn there(name: &str) -> bool {
    !matches!(name, "casting_airplay" | "casting_spotify") || api::available(name)
}

pub fn get() -> Value {
    let all: Map<String, Value> = ALLOWED
        .iter()
        .filter(|n| there(n))
        .filter_map(|n| Some((n.to_string(), api::get(n)?)))
        .collect();
    Value::Object(all)
}

/// Security-related settings (the radios here) stay as they are while a guest phone is connected:
/// the guest may be the one asking the assistant (docs/COMPANION.md 1.7).
fn check(name: &str, guest: bool) -> Result<(), String> {
    if !ALLOWED.contains(&name) {
        return Err(format!("unknown setting: {name}"));
    }
    if guest && matches!(name, "wifi" | "bluetooth") {
        return Err(format!("{name} cannot be changed while a guest's phone is connected"));
    }
    Ok(())
}

pub fn set(p: &Value) -> Result<Value, String> {
    let name = p["name"].as_str().ok_or("\"name\" is missing")?;
    let value = p["value"].clone();
    check(name, taunus_core::paths::guest_marker().exists())?;
    if !there(name) {
        return Err(format!("{name}: not available on this device"));
    }
    if name == "wifi" && value == json!(false) {
        radio::powered(Radio::Wifi)?;
        std::thread::spawn(move || {
            std::thread::sleep(WIFI_OFF_AFTER);
            if let Err(e) = radio::set_powered(Radio::Wifi, false) {
                eprintln!("taunus-skillsd: {e}");
            }
        });
        return Ok(json!({"in_seconds": WIFI_OFF_AFTER.as_secs()}));
    }
    if name == "adaptive_brightness" {
        api::store(&taunus_core::paths::config_dir(), name, &value).map_err(|e| e.text)?;
    } else {
        api::set(name, &value).map_err(|e| e.text)?;
    }
    Ok(json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_list() {
        for name in ALLOWED {
            assert!(api::names().any(|n| n == name), "{name}");
            assert!(check(name, false).is_ok());
        }
        for name in
            ["lock_screen_off", "developer", "browser_lock", "aod_no_lock", "rooted_debugging"]
        {
            assert!(check(name, false).is_err(), "{name}");
        }
    }

    #[test]
    fn guests_leave_the_radios_alone() {
        assert!(check("wifi", true).is_err() && check("bluetooth", true).is_err());
        assert!(check("wifi", false).is_ok() && check("font", true).is_ok());
    }
}
