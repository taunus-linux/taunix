//! ~/.config/taunus/settings.json: one JSON object shared by the shell, Settings, Setup and tdtd.
//! Unknown keys are kept as they are.
use crate::form::FormFactor;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

mod aod;
mod text;
pub use aod::{hhmm, Aod, AOD_CLOCK_NAMES, AOD_LIGHT};
pub use text::{scaled, write_text_files, DEFAULT_TEXT_STEP, TEXT_STEPS, TV_TEXT_STEP};

/// UI fonts (Settings > Display), all bundled with the theme: family name; the first is the
/// default.
pub const FONTS: [&str; 2] = ["Poppins", "Inter"];
/// Seconds the info banner (HUD) stays.
pub const HUD_STEPS: [u32; 6] = [1, 2, 3, 5, 8, 10];

#[derive(Clone, Debug)]
pub struct Settings {
    pub dir: PathBuf,
    pub map: Map<String, Value>,
}

impl Settings {
    pub fn file(dir: &Path) -> PathBuf {
        dir.join("settings.json")
    }

    /// Read settings from `dir` (missing or broken file = empty; a broken one is logged and set
    /// aside, so the next save does not overwrite it).
    pub fn load_from(dir: &Path) -> Settings {
        let map = read_map(&Self::file(dir)).unwrap_or_else(|e| {
            eprintln!("taunus: settings: {e}");
            if let Err(e) = crate::paths::set_aside(&Self::file(dir)) {
                eprintln!("taunus: settings: not set aside: {e}");
            }
            Map::new()
        });
        Settings { dir: dir.to_path_buf(), map }
    }

    pub fn load() -> Settings {
        Self::load_from(&crate::paths::config_dir())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.map.get(key)
    }
    pub fn bool(&self, key: &str) -> bool {
        self.map.get(key).and_then(Value::as_bool).unwrap_or(false)
    }
    pub fn bool_or(&self, key: &str, default: bool) -> bool {
        self.map.get(key).and_then(Value::as_bool).unwrap_or(default)
    }
    pub fn int(&self, key: &str) -> Option<i64> {
        self.map.get(key).and_then(Value::as_i64)
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        self.map.get(key).and_then(Value::as_str)
    }

    /// Developer › Form factor: None follows the device.
    pub fn form_factor_override(&self) -> Option<FormFactor> {
        self.str("form_factor").and_then(FormFactor::parse)
    }
    pub fn set_form_factor_override(form: Option<FormFactor>) -> std::io::Result<Settings> {
        Self::save([("form_factor".to_string(), form.map_or(Value::Null, |f| f.as_str().into()))])
    }
    /// The UI font family (one of `FONTS`).
    pub fn font(&self) -> &'static str {
        self.str("font").and_then(|f| FONTS.iter().find(|&&n| n == f)).copied().unwrap_or(FONTS[0])
    }
    pub fn hud_seconds(&self) -> u32 {
        match self.int("hud_seconds") {
            Some(v) if HUD_STEPS.contains(&(v as u32)) => v as u32,
            _ => 3,
        }
    }
    /// Screen edge of the system bar (privacy pill): "left" or "right".
    pub fn bar_side(&self) -> &'static str {
        if self.str("bar_side") == Some("right") {
            "right"
        } else {
            "left"
        }
    }
    /// The assistant (voice, Chat): "auto" (Claude, else Ollama, else Home Assistant: whichever
    /// account there is), "claude", "ollama", or "local" (the model on the device).
    /// taunus-accountsd decides from it.
    pub fn assistant_backend(&self) -> &str {
        self.str("assistant_backend").unwrap_or("auto")
    }
    /// Global transition animations (Settings > Display); on by default.
    pub fn animations(&self) -> bool {
        self.bool_or("animations", true)
    }
    /// Use a Home button in the system bar instead of the bottom navigation bar.
    pub fn nav_home_button(&self) -> bool {
        self.bool("nav_home_button")
    }
    /// Casting (taunus-castd, Settings > Casting), each on unless switched off:
    /// phones play here over Bluetooth,
    pub fn cast_bluetooth(&self) -> bool {
        self.bool_or("cast_bluetooth", true)
    }
    /// the device is an AirPlay speaker on the network,
    pub fn airplay_speaker(&self) -> bool {
        self.bool_or("airplay_speaker", true)
    }
    /// and a Spotify speaker (debug builds).
    pub fn spotify_speaker(&self) -> bool {
        self.bool_or("spotify_speaker", true)
    }
    /// Experimental: a strip along the screen edge with the privacy indicator (else a corner pill).
    pub fn system_bar(&self) -> bool {
        self.bool("system_bar")
    }
    /// Developer option: outline every element of every Slint app (only while developer mode is
    /// on).
    pub fn layout_bounds(&self) -> bool {
        self.developer() && self.bool("layout_bounds")
    }
    pub fn developer(&self) -> bool {
        self.bool("developer")
    }
    /// Developer option: phones may send LDAC (an unofficial decoder, see session/cast). Off unless
    /// switched on, and only while developer mode is on.
    pub fn bluetooth_ldac(&self) -> bool {
        self.developer() && self.bool("bluetooth_ldac")
    }
    /// Desktop ids of non-Taunus apps shown on the launcher anyway. Only while developer mode is
    /// on.
    pub fn launcher_apps(&self) -> Vec<String> {
        if !self.bool("developer") {
            return Vec::new();
        }
        self.get("launcher_apps")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }
    /// Settings › Security: turning the screen off also locks the device (with a passcode set). Off
    /// unless chosen.
    pub fn lock_on_screen_off(&self) -> bool {
        self.bool("lock_screen_off")
    }

    /// App lock: these apps ask for the passcode every time they come to the front (shell; ids from
    /// APP_LOCK_APPS).
    pub fn app_lock(&self) -> Vec<String> {
        self.get("app_lock")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }

    /// Where the device is (Settings › Location; the weather skill): `location` {lat, lon, name}.
    pub fn location(&self) -> Option<Location> {
        let v = self.get("location")?;
        let (lat, lon) = (v["lat"].as_f64()?, v["lon"].as_f64()?);
        ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then(|| Location {
            lat,
            lon,
            name: v["name"].as_str().unwrap_or("").to_string(),
        })
    }

    /// Merge `kv` into the file on disk (re-read first, so concurrent writers keep their keys).
    pub fn save_in(
        dir: &Path,
        kv: impl IntoIterator<Item = (String, Value)>,
    ) -> std::io::Result<Settings> {
        let mut s = Self::load_from(dir);
        for (k, v) in kv {
            s.map.insert(k, v);
        }
        let json = serde_json::to_vec(&Value::Object(s.map.clone()))?;
        crate::paths::write_atomic(&Self::file(dir), &json, None)?;
        Ok(s)
    }

    pub fn save(kv: impl IntoIterator<Item = (String, Value)>) -> std::io::Result<Settings> {
        Self::save_in(&crate::paths::config_dir(), kv)
    }
}

/// The object in the settings file; a missing file is an empty one.
fn read_map(path: &Path) -> Result<Map<String, Value>, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// See Settings::location.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub lat: f64,
    pub lon: f64,
    /// what the user sees ("Frankfurt am Main, Hessen, Germany")
    pub name: String,
}

impl Location {
    pub fn to_json(&self) -> Value {
        serde_json::json!({"lat": self.lat, "lon": self.lon, "name": self.name})
    }
}

/// Apps that can be locked: (desktop id without .desktop, name). The shell guards them by their
/// windows, so any app can be added here.
pub const APP_LOCK_APPS: &[(&str, &str)] = &[("taunus-browser", "Browser")];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_save_keeps_unknown_keys() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            Settings::file(d.path()),
            br#"{"other_program_key": [1,2], "text_step": 3}"#,
        )
        .unwrap();
        let s = Settings::load_from(d.path());
        assert_eq!(s.text_step(), 3);
        Settings::save_in(d.path(), [("developer".into(), Value::Bool(true))]).unwrap();
        let s = Settings::load_from(d.path());
        assert!(s.developer());
        assert_eq!(s.get("other_program_key"), Some(&serde_json::json!([1, 2])));
    }

    #[test]
    fn a_broken_file_is_an_error_and_a_missing_one_is_not() {
        let d = tempfile::tempdir().unwrap();
        let p = Settings::file(d.path());
        assert!(read_map(&p).unwrap().is_empty());
        for broken in ["{", "[1]"] {
            std::fs::write(&p, broken).unwrap();
            assert!(read_map(&p).is_err());
        }
    }

    #[test]
    fn saving_over_a_broken_file_keeps_it() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(Settings::file(d.path()), "{half").unwrap();
        Settings::save_in(d.path(), [("developer".into(), Value::Bool(true))]).unwrap();
        assert_eq!(std::fs::read(d.path().join("settings.json.broken")).unwrap(), b"{half");
    }

    #[test]
    fn defaults_and_bounds() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load_from(d.path()).text_step_for(FormFactor::Tab), DEFAULT_TEXT_STEP);
        assert_eq!(Settings::load_from(d.path()).text_step_for(FormFactor::Tv), TV_TEXT_STEP);
        std::fs::write(
            Settings::file(d.path()),
            br#"{"text_step": 9, "hud_seconds": 4, "bar_side": "up"}"#,
        )
        .unwrap();
        let s = Settings::load_from(d.path());
        assert_eq!(
            (s.text_step_for(FormFactor::Tab), s.hud_seconds(), s.bar_side()),
            (DEFAULT_TEXT_STEP, 3, "left")
        );
        std::fs::write(Settings::file(d.path()), b"[1]").unwrap();
        assert!(Settings::load_from(d.path()).map.is_empty());
    }

    #[test]
    fn form_factor_override() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load_from(d.path()).form_factor_override(), None);
        Settings::save_in(d.path(), [("form_factor".into(), "tv".into())]).unwrap();
        assert_eq!(Settings::load_from(d.path()).form_factor_override(), Some(FormFactor::Tv));
        Settings::save_in(d.path(), [("form_factor".into(), "phone".into())]).unwrap();
        assert_eq!(Settings::load_from(d.path()).form_factor_override(), None);
        // a chosen text size wins over the TV default
        Settings::save_in(d.path(), [("text_step".into(), 0.into())]).unwrap();
        assert_eq!(Settings::load_from(d.path()).text_step_for(FormFactor::Tv), 0);
    }

    #[test]
    fn location() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load_from(d.path()).location(), None);
        let here = Location { lat: 50.11, lon: 8.68, name: "Frankfurt".into() };
        Settings::save_in(d.path(), [("location".into(), here.to_json())]).unwrap();
        assert_eq!(Settings::load_from(d.path()).location(), Some(here));
        Settings::save_in(
            d.path(),
            [("location".into(), serde_json::json!({"lat": 91, "lon": 0}))],
        )
        .unwrap();
        assert_eq!(Settings::load_from(d.path()).location(), None);
    }
}
