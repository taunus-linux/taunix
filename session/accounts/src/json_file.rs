//! The daemon's JSON files (mode 600). Failures are logged by position only: serde's messages
//! quote the values, and these files hold secrets.
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;

/// None when there is no file yet; an error says where it is broken, without its content.
pub fn try_read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|e| {
        let (file, line, column) = (path.display(), e.line(), e.column());
        format!("{file}: broken at line {line}, column {column}")
    })
}

/// The file's content; the default when it is missing or (logged) unreadable. An unreadable one
/// is set aside, so the next save does not overwrite it.
pub fn read<T: DeserializeOwned + Default>(path: &Path) -> T {
    match try_read(path) {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => {
            eprintln!("taunus-accountsd: {e}");
            if let Err(e) = taunus_core::paths::set_aside(path) {
                eprintln!("taunus-accountsd: {}: not set aside: {e}", path.display());
            }
            T::default()
        }
    }
}

pub fn try_write<T: Serialize>(path: &Path, value: &T, pretty: bool) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("can't save {}: {e}", path.display());
    let bytes = if pretty { serde_json::to_vec_pretty(value) } else { serde_json::to_vec(value) };
    let bytes = bytes.map_err(|e| fail(&e))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    taunus_core::paths::write_atomic(path, &bytes, Some(0o600)).map_err(|e| fail(&e))
}

/// Writes the file; a failure is logged, the daemon goes on with what it has in memory.
pub fn write<T: Serialize>(path: &Path, value: &T, pretty: bool) {
    if let Err(e) = try_write(path, value, pretty) {
        eprintln!("taunus-accountsd: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("taunus-accounts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn a_broken_file_is_reported_without_its_secrets() {
        let p = scratch("broken.json");
        std::fs::write(&p, r#"{"accounts":[],"next_id":"sk-very-secret"}"#).unwrap();
        let e = try_read::<Store>(&p).unwrap_err();
        assert!(e.contains("broken at line 1"), "{e}");
        assert!(!e.contains("sk-very-secret"), "{e}");
        assert!(read::<Store>(&p).accounts.is_empty());
        let aside = scratch("broken.json.broken");
        assert!(std::fs::read_to_string(&aside).unwrap().contains("sk-very-secret"));
        std::fs::remove_file(&aside).unwrap();
        assert!(try_read::<Store>(&p).unwrap().is_none(), "no file is no error");
    }

    #[test]
    fn a_failed_save_is_reported() {
        let blocker = scratch("not-a-folder");
        std::fs::write(&blocker, "").unwrap();
        let e = try_write(&blocker.join("accounts.json"), &Store::default(), true).unwrap_err();
        assert!(e.starts_with("can't save "), "{e}");
        std::fs::remove_file(&blocker).unwrap();
    }
}
