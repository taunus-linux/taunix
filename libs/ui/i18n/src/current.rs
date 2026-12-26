//! Which language: `language` in ~/.config/taunus/settings.json (read here, so that taunus-core
//! can use this crate).
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// The `language` of the settings file; no file or no entry is English, a broken file is an error.
fn parse(file: &Path) -> Result<String, String> {
    let fail = |e: String| format!("{}: {e}", file.display());
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(DEFAULT.into()),
        Err(e) => return Err(fail(e.to_string())),
    };
    let settings: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| fail(e.to_string()))?;
    let code = settings["language"].as_str().filter(|s| !s.is_empty());
    Ok(code.unwrap_or(DEFAULT).into())
}

/// English for a broken file, saying so once: it is read again every `RECHECK`.
fn read(file: &Path) -> String {
    static WARNED: AtomicBool = AtomicBool::new(false);
    parse(file).unwrap_or_else(|e| {
        if !WARNED.swap(true, Ordering::Relaxed) {
            eprintln!("taunus-i18n: using {DEFAULT}: {e}");
        }
        DEFAULT.into()
    })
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

    #[test]
    fn a_broken_settings_file_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("settings.json");
        assert_eq!(parse(&f).unwrap(), "en");
        std::fs::write(&f, "{").unwrap();
        assert!(parse(&f).unwrap_err().contains("settings.json"));
        assert_eq!(read(&f), "en");
        // there but not readable as a file
        assert!(parse(d.path()).is_err());
    }
}
