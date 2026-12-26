//! ~/.config/taunus/settings.json: one JSON object shared by the shell, Settings, Setup and tdtd.
//! Unknown keys are kept as they are.
use crate::form::FormFactor;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// Text size steps (Settings > Display): name and scale factor.
pub const TEXT_STEPS: [(&str, f32); 5] =
    [("Small", 1.0), ("Default", 1.2), ("Large", 1.4), ("Larger", 1.65), ("Largest", 1.9)];
pub const DEFAULT_TEXT_STEP: usize = 1;
/// UI fonts (Settings > Display), all bundled with the theme: family name; the first is the default.
pub const FONTS: [&str; 2] = ["Poppins", "Inter"];
/// Large: a TV is seen from afar.
pub const TV_TEXT_STEP: usize = 2;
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

    /// Read settings from `dir` (missing or broken file = empty).
    pub fn load_from(dir: &Path) -> Settings {
        let map = std::fs::read(Self::file(dir))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| match v {
                Value::Object(m) => Some(m),
                _ => None,
            })
            .unwrap_or_default();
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

    pub fn text_step(&self) -> usize {
        self.text_step_for(crate::form::form_factor())
    }
    /// The chosen step, else the form factor's default.
    pub fn text_step_for(&self, form: FormFactor) -> usize {
        match self.int("text_step") {
            Some(s) if (0..TEXT_STEPS.len() as i64).contains(&s) => s as usize,
            _ if form == FormFactor::Tv => TV_TEXT_STEP,
            _ => DEFAULT_TEXT_STEP,
        }
    }
    /// Developer › Form factor: None follows the device.
    pub fn form_factor_override(&self) -> Option<FormFactor> {
        self.str("form_factor").and_then(FormFactor::parse)
    }
    pub fn set_form_factor_override(form: Option<FormFactor>) -> std::io::Result<Settings> {
        Self::save([("form_factor".to_string(), form.map_or(Value::Null, |f| f.as_str().into()))])
    }
    pub fn text_scale(&self) -> f32 {
        TEXT_STEPS[self.text_step()].1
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
    /// The assistant (voice, Chat): "auto" (Claude, else Ollama, else Home Assistant: whichever account there
    /// is), "claude", "ollama", or "local" (the model on the device). taunus-accountsd decides from it.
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
    /// Casting (taunus-castd, Settings > Casting), each on unless switched off: phones play here over Bluetooth,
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
    /// Developer option: outline every element of every Slint app (only while developer mode is on).
    pub fn layout_bounds(&self) -> bool {
        self.developer() && self.bool("layout_bounds")
    }
    pub fn developer(&self) -> bool {
        self.bool("developer")
    }
    /// Developer option: phones may send LDAC (an unofficial decoder, see session/cast). Off unless switched on,
    /// and only while developer mode is on.
    pub fn bluetooth_ldac(&self) -> bool {
        self.developer() && self.bool("bluetooth_ldac")
    }
    /// Desktop ids of non-Taunus apps shown on the launcher anyway. Only while developer mode is on.
    pub fn launcher_apps(&self) -> Vec<String> {
        if !self.bool("developer") {
            return Vec::new();
        }
        self.get("launcher_apps")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    }
    /// Always-on display: shown instead of a black screen when the screen turns off.
    pub fn aod(&self) -> Aod {
        let step = |k: &str, d: i64| self.int(k).unwrap_or(d).clamp(0, 2) as usize;
        Aod {
            on: self.bool("aod"),
            clock: step("aod_clock", 1),
            date: self.get("aod_date").and_then(|v| v.as_bool()).unwrap_or(true),
            wallpaper: self.bool("aod_wallpaper"),
            light: step("aod_light", 1),
            scheduled: self.bool("aod_sched"),
            from: self.int("aod_from").unwrap_or(7 * 60).rem_euclid(24 * 60) as u32,
            until: self.int("aod_until").unwrap_or(23 * 60).rem_euclid(24 * 60) as u32,
        }
    }

    /// Settings › Security: turning the screen off also locks the device (with a passcode set). Off unless chosen.
    pub fn lock_on_screen_off(&self) -> bool {
        self.bool("lock_screen_off")
    }

    /// App lock: these apps ask for the passcode every time they come to the front (shell; ids from APP_LOCK_APPS).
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
        let data = serde_json::to_vec(&Value::Object(s.map.clone()))?;
        crate::paths::write_atomic(&Self::file(dir), &data, None)?;
        Ok(s)
    }

    pub fn save(kv: impl IntoIterator<Item = (String, Value)>) -> std::io::Result<Settings> {
        Self::save_in(&crate::paths::config_dir(), kv)
    }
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

/// Always-on display settings (see Settings::aod).
#[derive(Clone, Debug, PartialEq)]
pub struct Aod {
    pub on: bool,
    /// clock size: index into AOD_CLOCK_NAMES
    pub clock: usize,
    pub date: bool,
    /// dimmed wallpaper behind the clock instead of black
    pub wallpaper: bool,
    /// brightness: index into AOD_LIGHT
    pub light: usize,
    /// only between `from` and `until` (minutes of the day; may pass midnight)
    pub scheduled: bool,
    pub from: u32,
    pub until: u32,
}

impl Aod {
    /// Whether the always-on display shows at `minute` of the day (0..1440).
    pub fn shows_at(&self, minute: u32) -> bool {
        if !self.on {
            return false;
        }
        if !self.scheduled || self.from == self.until {
            return true;
        }
        if self.from < self.until {
            (self.from..self.until).contains(&minute)
        } else {
            minute >= self.from || minute < self.until
        }
    }
}

/// "07:30" for a minute of the day.
pub fn hhmm(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60 % 24, minute % 60)
}

pub const AOD_CLOCK_NAMES: [&str; 3] = ["Small", "Medium", "Large"];
pub const AOD_LIGHT_NAMES: [&str; 3] = ["Dim", "Medium", "Bright"];
/// backlight fraction while the always-on display shows
pub const AOD_LIGHT: [f32; 3] = [0.03, 0.08, 0.18];

/// Apps that can be locked: (desktop id without .desktop, name). The shell guards them by their windows,
/// so any app can be added here.
pub const APP_LOCK_APPS: &[(&str, &str)] = &[("taunus-browser", "Browser")];

/// Body text follows the factor fully; large display text (clock) only half as much.
pub fn scaled(px: f32, scale: f32) -> f32 {
    if px <= 24.0 {
        px * scale
    } else {
        px * (1.0 + (scale - 1.0) * 0.5)
    }
}

/// Persist a text-size step and the files other programs read it from (foot, GTK 3/4).
pub fn write_text_files(step: usize) -> std::io::Result<()> {
    let step = step.min(TEXT_STEPS.len() - 1);
    let scale = TEXT_STEPS[step].1;
    let font = Settings::save([
        ("text_step".to_string(), Value::from(step)),
        ("text_scale".to_string(), Value::from(scale as f64)),
    ])?
    .font();
    let size = (14.0 * scale).round() as i32;
    let cfg = crate::paths::config_dir();
    crate::paths::write_atomic(
        &cfg.join("foot-font.ini"),
        format!("font=DejaVu Sans Mono:size={size}\n").as_bytes(),
        None,
    )?;
    let gtk = format!("[Settings]\ngtk-font-name={font} {size}\ngtk-decoration-layout=\n");
    let xdg = crate::paths::xdg_config();
    crate::paths::write_atomic(&xdg.join("gtk-3.0/settings.ini"), gtk.as_bytes(), None)?;
    crate::paths::write_atomic(&xdg.join("gtk-4.0/settings.ini"), gtk.as_bytes(), None)
}

#[cfg(test)]
mod aod_tests {
    use super::*;
    fn aod(from: u32, until: u32) -> Aod {
        Aod {
            on: true,
            clock: 1,
            date: true,
            wallpaper: false,
            light: 1,
            scheduled: true,
            from,
            until,
        }
    }
    #[test]
    fn schedule_window() {
        let day = aod(7 * 60, 23 * 60);
        assert!(
            day.shows_at(7 * 60)
                && day.shows_at(12 * 60)
                && !day.shows_at(23 * 60)
                && !day.shows_at(3 * 60)
        );
        let night = aod(22 * 60, 6 * 60);
        assert!(
            night.shows_at(23 * 60)
                && night.shows_at(0)
                && night.shows_at(5 * 60 + 59)
                && !night.shows_at(12 * 60)
        );
        assert!(Aod { scheduled: false, ..aod(1, 2) }.shows_at(600));
        assert!(!Aod { on: false, ..aod(0, 1440) }.shows_at(600));
        assert_eq!(hhmm(7 * 60 + 5), "07:05");
    }
}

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

    #[test]
    fn scaling() {
        assert_eq!(scaled(20.0, 1.4), 28.0);
        assert_eq!(scaled(72.0, 1.4), 72.0 * 1.2);
    }
}
