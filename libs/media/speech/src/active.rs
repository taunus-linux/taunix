//! Which of the models on the device are used (settings.json `speech_languages`).
use crate::store::{dir, installed};
use std::path::{Path, PathBuf};
use taunus_core::settings::Settings;

/// At most this many languages listen at once (each question goes to all of them; the surest wins).
pub const MAX_ACTIVE: usize = 2;

/// The languages in use: the chosen ones that are on the device (at most `MAX_ACTIVE`), else the
/// device language's, else English, else the first there is.
pub fn active(dir: &Path, chosen: &[String], device_lang: &str) -> Vec<&'static str> {
    let have = installed(dir);
    let mut out: Vec<&'static str> = Vec::new();
    for c in chosen {
        let Some(c) = have.iter().find(|h| **h == c.as_str()) else { continue };
        if !out.contains(c) && out.len() < MAX_ACTIVE {
            out.push(c);
        }
    }
    if out.is_empty() {
        let base = device_lang.split(['-', '_']).next().unwrap_or("");
        out.extend(
            [device_lang, base, "en"]
                .into_iter()
                .find_map(|c| have.iter().find(|h| **h == c).copied())
                .or(have.first().copied()),
        );
    }
    out
}

/// settings.json `speech_languages`: what the user chose (may name models that are not on the
/// device).
pub fn chosen(s: &Settings) -> Vec<String> {
    s.get("speech_languages")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|c| c.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// The languages in use now and their model folders (what taunus-voice loads).
pub fn in_use() -> Vec<(&'static str, PathBuf)> {
    let d = dir();
    active(&d, &chosen(&Settings::load()), &taunus_i18n::current())
        .into_iter()
        .map(|c| (c, d.join(c)))
        .collect()
}

/// Takes `code` in or out of the languages in use (from those in use now). False: not possible
/// (already `MAX_ACTIVE`, not on the device, or it is the last one). Err: settings not saved.
pub fn set_active(code: &str, on: bool) -> Result<bool, String> {
    let d = dir();
    let mut list: Vec<String> = active(&d, &chosen(&Settings::load()), &taunus_i18n::current())
        .into_iter()
        .map(str::to_string)
        .collect();
    let has = list.iter().any(|c| c == code);
    if on && !has {
        if list.len() >= MAX_ACTIVE || !installed(&d).contains(&code) {
            return Ok(false);
        }
        list.push(code.to_string());
    } else if !on && has {
        if list.len() == 1 {
            return Ok(false);
        }
        list.retain(|c| c != code);
    }
    Settings::save([("speech_languages".to_string(), list.into())]).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_models() {
        let t = tempfile::tempdir().unwrap();
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(active(t.path(), &[], "de").is_empty());
        for c in ["en", "fr", "it"] {
            std::fs::create_dir_all(t.path().join(c).join("am")).unwrap();
            std::fs::create_dir_all(t.path().join(c).join("conf")).unwrap();
        }
        assert_eq!(active(t.path(), &[], "de"), ["en"], "no German: English");
        assert_eq!(active(t.path(), &[], "fr-FR"), ["fr"], "the device language");
        assert_eq!(active(t.path(), &v(&["fr", "it"]), "en"), ["fr", "it"], "the chosen ones");
        assert_eq!(active(t.path(), &v(&["fr", "it", "en"]), "en"), ["fr", "it"], "two at most");
        assert_eq!(active(t.path(), &v(&["de", "it"]), "xx"), ["it"], "chosen but not there");
        assert_eq!(active(t.path(), &v(&["de"]), "xx"), ["en"]);
    }
}
