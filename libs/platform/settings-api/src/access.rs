//! Reading and changing the settings, whether they live in settings.json or not.
use crate::table::{names, needs_flow, TABLE};
use crate::{live, stored};
use serde_json::Value;
use std::path::Path;
use taunus_companion_proto::api::SettingInfo;
use taunus_companion_proto::error::reason;
use taunus_companion_proto::{Code, Error};
use taunus_core::settings::Settings;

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
    TABLE.iter().find(|d| d.0 == name)?;
    stored::value(&Settings::load(), name).or_else(|| live::value(name))
}

/// Every setting with its type, tiers, availability, choices and value now.
pub fn schema() -> Vec<SettingInfo> {
    let s = Settings::load();
    TABLE
        .iter()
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
        _ if stored::value(&Settings::load(), name).is_some() => set_stored(name, v),
        _ => live::set(name, v),
    }
}

/// Write a setting of settings.json and have the shell follow.
fn set_stored(name: &str, v: &Value) -> Result<(), Error> {
    let Some(command) = store(&taunus_core::paths::config_dir(), name, v)? else {
        return Ok(());
    };
    if let Some(step) = command.strip_prefix("textsize ").and_then(|s| s.parse().ok()) {
        stored::text_files(step);
    }
    live::tell(&command)
}

/// Check and write one setting of settings.json in `dir`; the command that makes the shell follow.
pub fn store(dir: &Path, name: &str, v: &Value) -> Result<Option<String>, Error> {
    stored::store(dir, name, v)
}
