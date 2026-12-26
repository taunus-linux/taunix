//! Which language: `language` in ~/.config/taunus/settings.json (read here, so that taunus-core can use this crate).
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const DEFAULT: &str = "en";
/// a change of the setting is seen after this long
const RECHECK: Duration = Duration::from_millis(500);

static CACHE: Mutex<Option<(Instant, String)>> = Mutex::new(None);

fn settings_file() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
    let config = config.unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".config")
    });
    config.join("taunus/settings.json")
}

fn read(file: &Path) -> String {
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["language"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
        .unwrap_or_else(|| DEFAULT.into())
}

/// The language code in use, e.g. "en".
pub fn current() -> String {
    if let Ok(v) = std::env::var("TAUNUS_LANG") {
        return v;
    }
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match &*cache {
        Some((at, code)) if at.elapsed() < RECHECK => code.clone(),
        _ => {
            let code = read(&settings_file());
            *cache = Some((Instant::now(), code.clone()));
            code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_settings_else_english() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("settings.json");
        assert_eq!(read(&f), "en");
        std::fs::write(&f, r#"{"language":"template"}"#).unwrap();
        assert_eq!(read(&f), "template");
        std::fs::write(&f, r#"{"language":""}"#).unwrap();
        assert_eq!(read(&f), "en");
    }
}
