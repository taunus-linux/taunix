//! The settings that are not in settings.json: radios, Quick Share, sound, brightness, refresh
//! rate, and rooted debugging.
use crate::stored::switch;
use serde_json::{json, Value};
use taunus_companion_proto::api::AudioSet;
use taunus_companion_proto::Error;
use taunus_core::hw::Backlight;
use taunus_net::radio::{self, Radio};
use taunus_quickshare::{Choice, State};
use taunus_system::refresh;

const QUICK_SHARE: [(&str, Choice); 3] =
    [("off", Choice::Off), ("10min", Choice::TenMinutes), ("always", Choice::Always)];

fn rates() -> Vec<u32> {
    let profile = taunus_device::get().ok().and_then(|p| p.display.refresh.as_ref());
    profile.map(refresh::choices).unwrap_or_default()
}

/// The requested refresh rate, if it is one the display offers.
fn rate(v: &Value, rates: &[u32]) -> Option<u32> {
    let hz = u32::try_from(v.as_u64()?).ok()?;
    rates.contains(&hz).then_some(hz)
}

fn radio_of(name: &str) -> Option<Radio> {
    match name {
        "wifi" => Some(Radio::Wifi),
        "bluetooth" => Some(Radio::Bluetooth),
        _ => None,
    }
}

pub fn choices(name: &str) -> Vec<Value> {
    match name {
        "quick_share" => QUICK_SHARE.iter().map(|c| json!(c.0)).collect(),
        "refresh_rate" => rates().iter().map(|r| json!(r)).collect(),
        _ => Vec::new(),
    }
}

/// None: this device cannot tell (or does not have it).
pub fn value(name: &str) -> Option<Value> {
    if let Some(r) = radio_of(name) {
        return radio::powered(r).ok().map(|on| json!(on));
    }
    match name {
        "quick_share" => {
            let state = taunus_quickshare::state().ok()?;
            Some(json!(match state {
                State::Hidden => "off",
                State::For(_) => "10min",
                State::Always => "always",
            }))
        }
        "volume" => crate::audio::get().ok().map(|a| json!(a.volume)),
        "mute" => crate::audio::get().ok().map(|a| json!(a.mute)),
        "brightness" => {
            let b = Backlight::new();
            b.present().then(|| json!((b.get() * 100.0).round() as i64))
        }
        "rooted_debugging" => Some(json!(taunus_core::rootdebug::state().is_some())),
        "refresh_rate" => {
            let r = taunus_device::get().ok()?.display.refresh.as_ref()?;
            refresh::current(r).map(|hz| json!(hz))
        }
        _ => None,
    }
}

pub fn set(name: &str, v: &Value) -> Result<(), Error> {
    if let Some(r) = radio_of(name) {
        return radio::set_powered(r, switch(name, v)?).map_err(Error::failed);
    }
    let percent = || {
        v.as_u64()
            .filter(|n| *n <= 100)
            .map(|n| n as u8)
            .ok_or_else(|| Error::invalid(format!("{name} must be 0..100")))
    };
    match name {
        "quick_share" => {
            let choice = QUICK_SHARE
                .iter()
                .find(|c| v.as_str() == Some(c.0))
                .ok_or_else(|| Error::invalid("quick_share must be off, 10min or always"))?;
            taunus_quickshare::set(choice.1).map_err(Error::failed)
        }
        "volume" => {
            crate::audio::set(AudioSet { volume: Some(percent()?), mute: None }).map(|_| ())
        }
        "mute" => {
            crate::audio::set(AudioSet { volume: None, mute: Some(switch(name, v)?) }).map(|_| ())
        }
        "brightness" => {
            // not all the way to black: the phone may be the only way back
            Backlight::new().set(f32::from(percent()?.max(3)) / 100.0);
            Ok(())
        }
        // only off: on is a flow on the device
        "rooted_debugging" => {
            if switch(name, v)? {
                return Err(Error::forbidden());
            }
            tell("developer root off")
        }
        "refresh_rate" => {
            let hz =
                rate(v, &rates()).ok_or_else(|| Error::invalid("not a rate of this display"))?;
            refresh::ask(hz).map_err(Error::failed)
        }
        _ => Err(Error::invalid(format!("unknown setting: {name}"))),
    }
}

/// A command to the shell.
pub fn tell(command: &str) -> Result<(), Error> {
    if taunus_core::control::send(command) {
        Ok(())
    } else {
        Err(Error::failed("the shell does not answer"))
    }
}

/// A request to taunus-voice. False: it is not there.
pub fn tell_voice(request: Value) -> bool {
    use std::io::Write;
    let socket = taunus_core::paths::runtime_dir().join("taunus-voice.sock");
    std::os::unix::net::UnixStream::connect(socket)
        .and_then(|mut s| writeln!(s, "{request}"))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_offered_rates() {
        assert_eq!(rate(&json!(60), &[60, 90]), Some(60));
        assert_eq!(rate(&json!(75), &[60, 90]), None);
        assert_eq!(rate(&json!("60"), &[60, 90]), None);
        // must not wrap around to 60
        assert_eq!(rate(&json!((1u64 << 32) + 60), &[60, 90]), None);
    }
}
