//! The models on the device: `<data>/models/vosk/<code>/` holds an unpacked model (its `conf/` and
//! `am/`).
use crate::catalog::{find, MODELS};
use std::path::{Path, PathBuf};

/// Where the models are.
pub fn dir() -> PathBuf {
    taunus_core::paths::data_dir().join("models").join("vosk")
}

/// Codes of the models on the device (in catalog order).
pub fn installed(dir: &Path) -> Vec<&'static str> {
    MODELS.iter().filter(|m| complete(&dir.join(m.code))).map(|m| m.code).collect()
}

/// Whether `p` holds an unpacked model.
pub(crate) fn complete(p: &Path) -> bool {
    p.join("am").is_dir() && p.join("conf").is_dir()
}

/// Deletes the model of `code`. Err: not a language of the catalog, or not deleted (not there).
pub fn remove(dir: &Path, code: &str) -> Result<(), String> {
    let m = find(code).ok_or("unknown language")?;
    std::fs::remove_dir_all(dir.join(m.code)).map_err(|e| e.to_string())
}
