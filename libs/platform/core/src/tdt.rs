//! Computers allowed to use tdt: ~/.config/taunus/tdt-authorized, one "hexkey name" per line.
//! Pairing answers for a waiting tdtd go to ~/.config/taunus/tdt-auth/<key>.
use std::path::Path;

pub fn keys_in(dir: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(dir.join("tdt-authorized"))
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut it = l.trim().splitn(2, ' ');
            (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string())
        })
        .collect()
}

pub fn save_keys_in(dir: &Path, keys: &[(String, String)]) -> std::io::Result<()> {
    let s: String = keys.iter().map(|(k, n)| format!("{k} {n}\n")).collect();
    crate::paths::write_atomic(&dir.join("tdt-authorized"), s.as_bytes(), None)
}

pub fn answer_in(dir: &Path, key: &str, answer: &str) -> std::io::Result<()> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad key"));
    }
    let d = dir.join("tdt-auth");
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join(key), answer)
}

pub fn keys() -> Vec<(String, String)> {
    keys_in(&crate::paths::config_dir())
}
pub fn save_keys(keys: &[(String, String)]) -> std::io::Result<()> {
    save_keys_in(&crate::paths::config_dir(), keys)
}
pub fn answer(key: &str, answer: &str) -> std::io::Result<()> {
    answer_in(&crate::paths::config_dir(), key, answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let d = tempfile::tempdir().unwrap();
        assert!(keys_in(d.path()).is_empty());
        let k = vec![
            ("ab12".to_string(), "oc's laptop".to_string()),
            ("cd34".to_string(), String::new()),
        ];
        save_keys_in(d.path(), &k).unwrap();
        assert_eq!(keys_in(d.path()), k);
        answer_in(d.path(), "ab12", "allow").unwrap();
        assert!(answer_in(d.path(), "../x", "allow").is_err());
    }
}
