//! The settings by name (docs/COMPANION.md 1.8 and 2), for the companion app and the assistant's skills: what each
//! is, how much confirmation a change needs, its value, and changing it the way the Settings app does.
pub mod audio;
mod live;
mod stored;
#[cfg(test)]
mod tests;

use serde_json::Value;
use std::path::Path;
use taunus_companion_proto::api::{Flow, Kind, SettingInfo, Tier};
use taunus_companion_proto::error::reason;
use taunus_companion_proto::{Code, Error};
use taunus_core::settings::Settings;
use Tier::{C, D, L};

/// name, type, tier to turn on or set, tier to turn off, the flow of the L direction.
type Def = (&'static str, Kind, Tier, Tier, Option<Flow>);

const fn d(name: &'static str, kind: Kind) -> Def {
    (name, kind, D, D, None)
}

const TABLE: &[Def] = &[
    ("wifi", Kind::Bool, D, C, None),
    ("bluetooth", Kind::Bool, C, C, None),
    d("quick_share", Kind::Choice),
    d("casting_bluetooth", Kind::Bool),
    d("casting_airplay", Kind::Bool),
    d("casting_spotify", Kind::Bool),
    d("assistant_backend", Kind::Choice),
    d("speak_answers", Kind::Bool),
    d("volume", Kind::Int),
    d("mute", Kind::Bool),
    d("brightness", Kind::Int),
    d("adaptive_brightness", Kind::Bool),
    d("high_contrast", Kind::Bool),
    d("wallpaper_mode", Kind::Choice),
    d("wallpaper_collection", Kind::Choice),
    d("wallpaper_every", Kind::Int),
    d("text_size", Kind::Choice),
    d("font", Kind::Choice),
    d("banner_seconds", Kind::Int),
    d("animations", Kind::Bool),
    d("navigation", Kind::Choice),
    d("aod", Kind::Bool),
    d("aod_clock", Kind::Choice),
    d("aod_brightness", Kind::Choice),
    d("aod_date", Kind::Bool),
    d("aod_wallpaper", Kind::Bool),
    d("aod_schedule", Kind::Bool),
    d("aod_from", Kind::Time),
    d("aod_until", Kind::Time),
    ("aod_no_lock", Kind::Bool, L, D, Some(Flow::AodNoLock)),
    d("language", Kind::Choice),
    d("location", Kind::Location),
    ("browser_lock", Kind::Bool, D, L, Some(Flow::BrowserUnlock)),
    ("developer", Kind::Bool, L, C, Some(Flow::Developer)),
    ("rooted_debugging", Kind::Bool, L, C, Some(Flow::Rooted)),
    d("launcher_apps", Kind::List),
    d("layout_bounds", Kind::Bool),
    d("ldac", Kind::Bool),
    ("form_factor", Kind::Choice, C, C, None),
    d("system_bar", Kind::Bool),
    d("bar_side", Kind::Choice),
    d("refresh_rate", Kind::Int),
];

fn defs() -> std::slice::Iter<'static, Def> {
    TABLE.iter()
}

pub fn names() -> impl Iterator<Item = &'static str> {
    defs().map(|d| d.0)
}

/// Whether the setting does something on this device (and build).
pub fn available(name: &str) -> bool {
    let installed = |p: &str| Path::new(p).exists();
    match name {
        "casting_airplay" => installed("/usr/bin/shairport-sync"),
        "casting_spotify" => taunus_core::DEBUG_BUILD && installed("/usr/bin/spotifyd"),
        // stored, but nothing follows them yet
        "adaptive_brightness" | "high_contrast" => false,
        "launcher_apps" | "layout_bounds" | "ldac" => Settings::load().developer(),
        "brightness" => taunus_core::hw::Backlight::new().present(),
        "refresh_rate" => taunus_device::get().is_ok_and(|p| p.display.refresh.is_some()),
        _ => true,
    }
}

/// The value now (None: no such setting, or the device cannot tell).
pub fn get(name: &str) -> Option<Value> {
    defs().find(|d| d.0 == name)?;
    stored::value(&Settings::load(), name).or_else(|| live::value(name))
}

pub fn schema() -> Vec<SettingInfo> {
    let s = Settings::load();
    defs()
        .map(|&(name, kind, tier, off, flow)| {
            let value = stored::value(&s, name).or_else(|| live::value(name));
            let mut choices = stored::choices(name);
            choices.extend(live::choices(name));
            if name == "launcher_apps" {
                choices = taunus_core::apps::all()
                    .into_iter()
                    .filter(|a| a.should_show() && !a.is_taunus())
                    .map(|a| a.id.into())
                    .collect();
            }
            let percent = matches!(name, "volume" | "brightness");
            SettingInfo {
                name: name.into(),
                kind,
                tier,
                tier_off: (off != tier).then_some(off),
                flow,
                available: available(name) && value.is_some(),
                min: percent.then_some(0),
                max: percent.then_some(100),
                choices,
                value: value.unwrap_or(Value::Null),
            }
        })
        .collect()
}

/// The flow a change needs instead, if its direction is one for the passcode on the device.
pub fn needs_flow(name: &str, v: &Value) -> Option<Flow> {
    let def = defs().find(|d| d.0 == name)?;
    let tier = if v.as_bool() == Some(false) { def.3 } else { def.2 };
    (tier == L).then_some(def.4).flatten()
}

/// Change a setting. A change in the passcode direction is refused with the flow's name.
pub fn set(name: &str, v: &Value) -> Result<(), Error> {
    if !names().any(|n| n == name) {
        return Err(Error::invalid(format!("unknown setting: {name}")));
    }
    if !available(name) {
        return Err(Error::unsupported(format!("{name}: not available on this device")));
    }
    if let Some(flow) = needs_flow(name, v) {
        let flow = serde_json::to_value(flow)
            .ok()
            .and_then(|f| f.as_str().map(str::to_string))
            .unwrap_or_default();
        return Err(Error::new(Code::Forbidden, flow).because(reason::NEEDS_FLOW));
    }
    match name {
        // taunus-voice writes it and fetches the voices; without it only the setting is written
        "speak_answers" => {
            let on = stored::switch(name, v)?;
            if live::tell_voice(serde_json::json!({ "speak_answers": on })) {
                return Ok(());
            }
            store(&taunus_core::paths::config_dir(), name, v).map(|_| ())
        }
        // the shell stops tdtd and rooted debugging with it
        "developer" => {
            if stored::switch(name, v)? {
                return Err(Error::forbidden());
            }
            live::tell("developer off")
        }
        _ if stored::value(&Settings::load(), name).is_some() => {
            let command = store(&taunus_core::paths::config_dir(), name, v)?;
            if let Some(c) = command {
                if let Some(step) = c.strip_prefix("textsize ").and_then(|s| s.parse().ok()) {
                    stored::text_files(step);
                }
                live::tell(&c)?;
            }
            Ok(())
        }
        _ => live::set(name, v),
    }
}

/// Check and write one setting of settings.json in `dir`; the command that makes the shell follow.
pub fn store(dir: &Path, name: &str, v: &Value) -> Result<Option<String>, Error> {
    stored::store(dir, name, v)
}
