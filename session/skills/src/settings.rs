//! The settings a skill with `"settings": true` may read and change (`taunus/settings.get` / `.set`): this list and
//! nothing else, each value checked. Nothing that guards the device (passcode, lock, developer options) is on it.
//! Changes go the same way as from the Settings app.
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::Duration;
use taunus_core::settings::{hhmm, write_text_files, Settings, FONTS, HUD_STEPS, TEXT_STEPS};
use taunus_net::radio::{self, Radio};

const CLOCK_SIZES: [&str; 3] = ["small", "medium", "large"];
const AOD_LIGHT: [&str; 3] = ["dim", "medium", "bright"];
/// The assistant that switched Wi-Fi off may be online: time to tell the user first.
const WIFI_OFF_AFTER: Duration = Duration::from_secs(8);

/// name in the skill, key in settings.json
const SWITCHES: [(&str, &str); 9] = [
    ("casting_bluetooth", "cast_bluetooth"),
    ("casting_airplay", "airplay_speaker"),
    ("casting_spotify", "spotify_speaker"),
    ("adaptive_brightness", "adaptive_brightness"),
    ("animations", "animations"),
    ("aod", "aod"),
    ("aod_date", "aod_date"),
    ("aod_wallpaper", "aod_wallpaper"),
    ("aod_schedule", "aod_sched"),
];

/// Casting receivers that are not on this device (or this build) are neither shown nor switched.
fn available(name: &str) -> bool {
    let installed = |p: &str| Path::new(p).exists();
    match name {
        "casting_airplay" => installed("/usr/bin/shairport-sync"),
        "casting_spotify" => taunus_core::DEBUG_BUILD && installed("/usr/bin/spotifyd"),
        _ => true,
    }
}

pub fn get() -> Value {
    let mut all = stored(&Settings::load());
    all.retain(|name, _| available(name));
    for (name, r) in [("wifi", Radio::Wifi), ("bluetooth", Radio::Bluetooth)] {
        if let Ok(on) = radio::powered(r) {
            all.insert(name.into(), on.into());
        }
    }
    Value::Object(all)
}

/// Everything that lives in settings.json, in the skill's terms.
fn stored(s: &Settings) -> Map<String, Value> {
    let aod = s.aod();
    let v = json!({
        "casting_bluetooth": s.cast_bluetooth(),
        "casting_airplay": s.airplay_speaker(),
        "casting_spotify": s.spotify_speaker(),
        "adaptive_brightness": s.bool("adaptive_brightness"),
        "animations": s.animations(),
        "text_size": TEXT_STEPS[s.text_step()].0.to_lowercase(),
        "font": s.font(),
        "banner_seconds": s.hud_seconds(),
        "aod": aod.on,
        "aod_clock": CLOCK_SIZES[aod.clock],
        "aod_brightness": AOD_LIGHT[aod.light],
        "aod_date": aod.date,
        "aod_wallpaper": aod.wallpaper,
        "aod_schedule": aod.scheduled,
        "aod_from": hhmm(aod.from),
        "aod_until": hhmm(aod.until),
    });
    v.as_object().cloned().unwrap_or_default()
}

pub fn set(p: &Value) -> Result<Value, String> {
    let name = p["name"].as_str().ok_or("\"name\" is missing")?;
    let value = &p["value"];
    if !available(name) {
        return Err(format!("{name}: not available on this device"));
    }
    let r = match name {
        "wifi" => Some(Radio::Wifi),
        "bluetooth" => Some(Radio::Bluetooth),
        _ => None,
    };
    if let Some(r) = r {
        let on = switch(name, value)?;
        if r == Radio::Wifi && !on {
            radio::powered(r)?;
            std::thread::spawn(move || {
                std::thread::sleep(WIFI_OFF_AFTER);
                if let Err(e) = radio::set_powered(r, false) {
                    eprintln!("taunus-skillsd: {e}");
                }
            });
            return Ok(json!({"in_seconds": WIFI_OFF_AFTER.as_secs()}));
        }
        radio::set_powered(r, on)?;
        return Ok(json!({}));
    }
    if name == "text_size" {
        let step = choice(name, value, &TEXT_STEPS.map(|s| s.0))?;
        write_text_files(step).map_err(|e| e.to_string())?;
        taunus_core::control::send(&format!("textsize {step}"));
        return Ok(json!({}));
    }
    // the shell follows these at once; it reads the others when it needs them
    if let Some(command) = store(&taunus_core::paths::config_dir(), name, value)? {
        taunus_core::control::send(&command);
    }
    Ok(json!({}))
}

/// Check and write one setting; the command that makes the shell follow, if it needs one.
fn store(dir: &Path, name: &str, value: &Value) -> Result<Option<String>, String> {
    let (key, v, command): (&str, Value, Option<String>) = if let Some(&(_, key)) = SWITCHES.iter().find(|s| s.0 == name) {
        let on = switch(name, value)?;
        let command = (key == "animations").then(|| format!("animations {}", if on { "on" } else { "off" }));
        (key, on.into(), command)
    } else {
        match name {
            "font" => ("font", FONTS[choice(name, value, &FONTS)?].into(), Some("font".into())),
            "banner_seconds" => {
                let n = value.as_u64().and_then(|n| HUD_STEPS.iter().find(|&&s| u64::from(s) == n));
                ("hud_seconds", (*n.ok_or_else(|| format!("{name} must be one of {HUD_STEPS:?}"))?).into(), None)
            }
            "aod_clock" => ("aod_clock", choice(name, value, &CLOCK_SIZES)?.into(), None),
            "aod_brightness" => ("aod_light", choice(name, value, &AOD_LIGHT)?.into(), None),
            "aod_from" | "aod_until" => (if name == "aod_from" { "aod_from" } else { "aod_until" }, minute(name, value)?.into(), None),
            _ => return Err(format!("unknown setting: {name}")),
        }
    };
    Settings::save_in(dir, [(key.to_string(), v)]).map_err(|e| e.to_string())?;
    Ok(command)
}

fn switch(name: &str, v: &Value) -> Result<bool, String> {
    v.as_bool().ok_or_else(|| format!("{name} must be true or false"))
}

fn choice(name: &str, v: &Value, names: &[&str]) -> Result<usize, String> {
    v.as_str()
        .and_then(|v| names.iter().position(|n| n.eq_ignore_ascii_case(v)))
        .ok_or_else(|| format!("{name} must be one of: {}", names.join(", ")))
}

/// "HH:MM" to the minute of the day.
fn minute(name: &str, v: &Value) -> Result<u32, String> {
    v.as_str()
        .and_then(|t| t.split_once(':'))
        .and_then(|(h, m)| Some((h.parse::<u32>().ok().filter(|h| *h < 24)?, m.parse::<u32>().ok().filter(|m| *m < 60)?)))
        .map(|(h, m)| h * 60 + m)
        .ok_or_else(|| format!("{name} must be a time like \"07:30\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_and_stores() {
        let d = tempfile::tempdir().unwrap();
        let put = |name: &str, v: Value| store(d.path(), name, &v);
        assert_eq!(put("animations", json!(false)).unwrap().as_deref(), Some("animations off"));
        assert_eq!(put("font", json!("inter")).unwrap().as_deref(), Some("font"));
        for (name, v) in [("banner_seconds", json!(8)), ("aod", json!(true)), ("aod_clock", json!("large")),
            ("aod_brightness", json!("Dim")), ("aod_schedule", json!(true)), ("aod_from", json!("22:15")), ("aod_until", json!("6:00"))] {
            assert_eq!(put(name, v).unwrap(), None, "{name}");
        }
        let now = stored(&Settings::load_from(d.path()));
        assert_eq!((&now["animations"], &now["font"], &now["banner_seconds"]), (&json!(false), &json!("Inter"), &json!(8)));
        assert_eq!((&now["aod_clock"], &now["aod_brightness"], &now["aod_from"], &now["aod_until"]),
            (&json!("large"), &json!("dim"), &json!("22:15"), &json!("06:00")));
    }

    #[test]
    fn refuses_the_rest() {
        let d = tempfile::tempdir().unwrap();
        for (name, v) in [("lock_screen_off", json!(false)), ("developer", json!(true)), ("aod", json!("on")), ("banner_seconds", json!(4)),
            ("font", json!("Comic Sans")), ("aod_from", json!("24:00")), ("aod_until", json!(600))] {
            assert!(store(d.path(), name, &v).is_err(), "{name}");
        }
        assert!(!Settings::file(d.path()).exists());
    }
}
