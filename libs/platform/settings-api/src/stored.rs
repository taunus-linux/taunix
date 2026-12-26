//! The settings that live in settings.json: name, key, shape, and what tells the shell to follow.
use serde_json::{json, Value};
use std::path::Path;
use taunus_companion_proto::Error;
use taunus_core::settings::{
    hhmm, write_text_files, Settings, APP_LOCK_APPS, FONTS, HUD_STEPS, TEXT_STEPS,
};

pub const WALLPAPER_MODES: [(&str, i64); 3] = [("shape", 1), ("color", 0), ("pictures", 2)];
const WALLPAPER_EVERY: [u64; 6] = [0, 5, 15, 60, 360, 1440];
const SIZES: [&str; 3] = ["small", "medium", "large"];
const LIGHT: [&str; 3] = ["dim", "medium", "bright"];
const BACKENDS: [&str; 4] = ["auto", "claude", "ollama", "local"];
const LANGUAGES: [&str; 2] = ["en", "de"];
const FORMS: [&str; 3] = ["auto", "tab", "tv"];
const SIDES: [&str; 2] = ["left", "right"];
const NAVIGATION: [&str; 2] = ["bar", "home_button"];

/// On/off settings: name, key, value when unset, and the shell command ("" none).
const SWITCHES: [(&str, &str, bool, &str); 15] = [
    ("casting_bluetooth", "cast_bluetooth", true, ""),
    ("casting_airplay", "airplay_speaker", true, ""),
    ("casting_spotify", "spotify_speaker", true, ""),
    ("adaptive_brightness", "adaptive_brightness", false, ""),
    ("high_contrast", "high_contrast", false, ""),
    ("animations", "animations", true, "animations"),
    ("aod", "aod", false, ""),
    ("aod_date", "aod_date", true, ""),
    ("aod_wallpaper", "aod_wallpaper", false, ""),
    ("aod_schedule", "aod_sched", false, ""),
    ("aod_no_lock", "aod_nolock", false, ""),
    ("system_bar", "system_bar", false, "bar"),
    ("layout_bounds", "layout_bounds", false, ""),
    ("ldac", "bluetooth_ldac", false, ""),
    ("speak_answers", "speak_answers", false, ""),
];

pub fn choices(name: &str) -> Vec<Value> {
    let words = |l: &[&str]| l.iter().map(|w| json!(w)).collect();
    match name {
        "wallpaper_mode" => WALLPAPER_MODES.iter().map(|m| json!(m.0)).collect(),
        "wallpaper_every" => WALLPAPER_EVERY.iter().map(|m| json!(m)).collect(),
        // "" is the Backgrounds folder itself
        "wallpaper_collection" => std::iter::once(String::new())
            .chain(taunus_core::paths::background_collections())
            .map(Value::from)
            .collect(),
        "text_size" => TEXT_STEPS.iter().map(|s| json!(s.0.to_lowercase())).collect(),
        "font" => words(&FONTS),
        "banner_seconds" => HUD_STEPS.iter().map(|s| json!(s)).collect(),
        "aod_clock" => words(&SIZES),
        "aod_brightness" => words(&LIGHT),
        "assistant_backend" => words(&BACKENDS),
        "language" => words(&LANGUAGES),
        "form_factor" => words(&FORMS),
        "bar_side" => words(&SIDES),
        "navigation" => words(&NAVIGATION),
        _ => Vec::new(),
    }
}

/// The value of a stored setting; None for names that are not stored here.
pub fn value(s: &Settings, name: &str) -> Option<Value> {
    if let Some(&(_, key, default, _)) = SWITCHES.iter().find(|w| w.0 == name) {
        return Some(json!(s.bool_or(key, default)));
    }
    let aod = s.aod();
    Some(match name {
        "wallpaper_mode" => {
            let at = s.int("wallpaper_mode").unwrap_or(1);
            json!(WALLPAPER_MODES.iter().find(|m| m.1 == at).map_or("shape", |m| m.0))
        }
        "wallpaper_every" => json!(s.int("wallpaper_every").unwrap_or(5)),
        "wallpaper_collection" => json!(s
            .str("wallpaper_collection")
            .filter(|c| choices(name).iter().any(|k| k == c))
            .unwrap_or("")),
        "text_size" => json!(TEXT_STEPS[s.text_step()].0.to_lowercase()),
        "font" => json!(s.font()),
        "banner_seconds" => json!(s.hud_seconds()),
        "aod_clock" => json!(SIZES[aod.clock]),
        "aod_brightness" => json!(LIGHT[aod.light]),
        "aod_from" => json!(hhmm(aod.from)),
        "aod_until" => json!(hhmm(aod.until)),
        "assistant_backend" => json!(s.assistant_backend()),
        "language" => json!(s.str("language").filter(|l| !l.is_empty()).unwrap_or("en")),
        "form_factor" => json!(s.form_factor_override().map_or("auto", |f| f.as_str())),
        "bar_side" => json!(s.bar_side()),
        "navigation" => json!(NAVIGATION[usize::from(s.nav_home_button())]),
        "location" => s
            .location()
            .map_or(Value::Null, |l| json!({"lat": l.lat, "lon": l.lon, "name": l.name})),
        "browser_lock" => json!(s.app_lock().iter().any(|a| a == APP_LOCK_APPS[0].0)),
        "developer" => json!(s.developer()),
        "launcher_apps" => json!(s.launcher_apps()),
        _ => return None,
    })
}

pub fn switch(name: &str, v: &Value) -> Result<bool, Error> {
    v.as_bool().ok_or_else(|| Error::invalid(format!("{name} must be true or false")))
}

fn pick(name: &str, v: &Value) -> Result<usize, Error> {
    let all = choices(name);
    let found = all.iter().position(|c| match (c.as_str(), v.as_str()) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => c == v,
    });
    found.ok_or_else(|| {
        let list: Vec<String> =
            all.iter().map(|c| c.as_str().map_or_else(|| c.to_string(), str::to_string)).collect();
        Error::invalid(format!("{name} must be one of: {}", list.join(", ")))
    })
}

/// "HH:MM" to the minute of the day.
fn minute(name: &str, v: &Value) -> Result<u32, Error> {
    v.as_str()
        .and_then(|t| t.split_once(':'))
        .and_then(|(h, m)| {
            Some((
                h.parse::<u32>().ok().filter(|h| *h < 24)?,
                m.parse::<u32>().ok().filter(|m| *m < 60)?,
            ))
        })
        .map(|(h, m)| h * 60 + m)
        .ok_or_else(|| Error::invalid(format!("{name} must be a time like \"07:30\"")))
}

fn location(v: &Value) -> Result<Value, Error> {
    if v.is_null() {
        return Ok(Value::Null);
    }
    let bad = || Error::invalid("location must be {lat, lon, name} or null");
    let (lat, lon) = (v["lat"].as_f64().ok_or_else(bad)?, v["lon"].as_f64().ok_or_else(bad)?);
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Err(bad());
    }
    let name: String =
        v["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(200).collect();
    Ok(json!({"lat": lat, "lon": lon, "name": name}))
}

/// Check and write one stored setting; the command that makes the shell follow, if it needs one.
pub fn store(dir: &Path, name: &str, v: &Value) -> Result<Option<String>, Error> {
    let save = |key: &str, v: Value| {
        Settings::save_in(dir, [(key.to_string(), v)])
            .map(|_| ())
            .map_err(|e| Error::failed(e.to_string()))
    };
    let on_off = |on: bool| if on { "on" } else { "off" };
    if let Some(&(_, key, _, command)) = SWITCHES.iter().find(|w| w.0 == name) {
        let on = switch(name, v)?;
        save(key, on.into())?;
        return Ok((!command.is_empty()).then(|| format!("{command} {}", on_off(on))));
    }
    let mut command = None;
    match name {
        "wallpaper_mode" => {
            save("wallpaper_mode", WALLPAPER_MODES[pick(name, v)?].1.into())?;
            command = Some("wallpaper reload".to_string());
        }
        "wallpaper_every" => save("wallpaper_every", WALLPAPER_EVERY[pick(name, v)?].into())?,
        "wallpaper_collection" => {
            let all = choices(name);
            save("wallpaper_collection", all[pick(name, v)?].clone())?;
            // the marks and the shown picture belong to the old folder
            save("wallpaper_pictures", json!([]))?;
            save("wallpaper_picture", json!(""))?;
            command = Some("wallpaper reload".to_string());
        }
        "text_size" => {
            let step = pick(name, v)?;
            save("text_step", step.into())?;
            command = Some(format!("textsize {step}"));
        }
        "font" => {
            save("font", FONTS[pick(name, v)?].into())?;
            command = Some("font".into());
        }
        "banner_seconds" => save("hud_seconds", HUD_STEPS[pick(name, v)?].into())?,
        "aod_clock" => save("aod_clock", pick(name, v)?.into())?,
        "aod_brightness" => save("aod_light", pick(name, v)?.into())?,
        "aod_from" | "aod_until" => save(name, minute(name, v)?.into())?,
        "assistant_backend" => save(name, BACKENDS[pick(name, v)?].into())?,
        "language" => save(name, LANGUAGES[pick(name, v)?].into())?,
        "form_factor" => {
            let i = pick(name, v)?;
            save(name, if i == 0 { Value::Null } else { FORMS[i].into() })?;
        }
        "bar_side" => {
            let side = SIDES[pick(name, v)?];
            save(name, side.into())?;
            command = Some(format!("bar {side}"));
        }
        "navigation" => {
            let home = pick(name, v)? == 1;
            save("nav_home_button", home.into())?;
            command = Some(format!("nav {}", if home { "home" } else { "bar" }));
        }
        "location" => save(name, location(v)?)?,
        "browser_lock" => {
            let app = APP_LOCK_APPS[0].0;
            let mut list = Settings::load_from(dir).app_lock();
            list.retain(|a| a != app);
            if switch(name, v)? {
                list.push(app.to_string());
            }
            save("app_lock", json!(list))?;
        }
        "launcher_apps" => {
            let list: Option<Vec<&str>> =
                v.as_array().and_then(|a| a.iter().map(Value::as_str).collect());
            let list = list
                .filter(|l| l.len() <= 100)
                .ok_or_else(|| Error::invalid("launcher_apps must be a list of app ids"))?;
            save(name, json!(list))?;
        }
        _ => return Err(Error::invalid(format!("unknown setting: {name}"))),
    }
    Ok(command)
}

/// The files that follow the text size (GTK, foot), as Settings writes them.
pub fn text_files(step: usize) {
    if let Err(e) = write_text_files(step) {
        eprintln!("settings-api: text size files: {e}");
    }
}
