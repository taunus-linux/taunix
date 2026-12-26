//! The profile itself and the checks a parsed one has to pass.
use crate::{Audio, Camera, Display, FormFactor, Keys, Storage, Touch, Usb};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// short name (hostname, USB serial fallback)
    pub id: String,
    /// what the user sees ("Echo Show 8 (2nd gen)")
    pub name: String,
    /// "tab" (touch screen, held or close) or "tv" (remote, seen from afar); tab when unset
    #[serde(default)]
    pub form_factor: FormFactor,
    pub display: Display,
    pub touch: Option<Touch>,
    #[serde(default)]
    pub keys: Keys,
    pub storage: Storage,
    pub usb: Usb,
    pub audio: Option<Audio>,
    #[serde(default)]
    pub camera: Camera,
}

impl Profile {
    /// Parse and check a profile.
    pub fn parse(text: &str) -> Result<Profile, String> {
        let p: Profile = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_string())?;
        if !is_quarter_turn(p.display.rotation) {
            return Err(format!(
                "display.rotation must be 0, 90, 180 or 270, not {}",
                p.display.rotation
            ));
        }
        if p.camera.capture.as_ref().is_some_and(|c| !is_quarter_turn(c.rotation)) {
            return Err("camera.capture.rotation must be 0, 90, 180 or 270".into());
        }
        if p.display.refresh.as_ref().is_some_and(|r| r.min == 0 || r.min >= r.max) {
            return Err("display.refresh: 0 < min < max".into());
        }
        if p.id.is_empty()
            || !p.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!("id {:?}: lower case letters, digits and '-' only", p.id));
        }
        if p.audio.as_ref().and_then(|a| a.initial_volume).is_some_and(|v| v > 100) {
            return Err("audio.initial_volume is a percentage (0..100)".into());
        }
        Ok(p)
    }
}

fn is_quarter_turn(degrees: u16) -> bool {
    matches!(degrees, 0 | 90 | 180 | 270)
}
