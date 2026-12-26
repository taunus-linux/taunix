//! Device passcode (Settings > Security). Only a salted PBKDF2-SHA256 hash is stored, mode 0600:
//! {"salt": hex, "rounds": n, "length": digits, "hash": hex}. Same format the Python UI wrote.
//! Only taunus-authd keeps one (/data/keys/authd, root only); the user's programs ask it
//! (`crate::authd`). The `*_in` functions are its; `enabled`/`length`/`check`/`set` on the user's
//! config dir are what older systems kept there (Settings removes that copy, authd imports it
//! once).
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MIN: usize = 4;
pub const MAX: usize = 32;
pub const ROUNDS: u32 = 120_000;
/// A record asking for more rounds than this is refused (a check would take hours).
pub const MAX_ROUNDS: u32 = 1_000_000;

pub fn file(dir: &Path) -> PathBuf {
    dir.join("passcode")
}

struct Record {
    salt: Vec<u8>,
    hash: Vec<u8>,
    rounds: u32,
    length: Option<usize>,
}

fn parse(b: &[u8]) -> Option<Record> {
    let v: Value = serde_json::from_slice(b).ok()?;
    let salt = hex::decode(v.get("salt")?.as_str()?).ok()?;
    let hash = hex::decode(v.get("hash")?.as_str()?).ok()?;
    let rounds = v.get("rounds").and_then(Value::as_u64).unwrap_or(ROUNDS as u64);
    if hash.len() != 32 || !(1..=MAX_ROUNDS as u64).contains(&rounds) {
        return None;
    }
    let length = v
        .get("length")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .filter(|n| (MIN..=MAX).contains(n));
    Some(Record { salt, hash, rounds: rounds as u32, length })
}

fn record(dir: &Path) -> Option<Record> {
    parse(&std::fs::read(file(dir)).ok()?)
}

/// Is this a usable passcode record?
pub fn valid(b: &[u8]) -> bool {
    parse(b).is_some()
}

fn derive(code: &str, salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(code.as_bytes(), salt, rounds, &mut out);
    out
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Is a passcode set? A record that is there but cannot be read counts: it locks, no code opens
/// it.
pub fn enabled_in(dir: &Path) -> bool {
    !matches!(file(dir).symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}
/// Number of digits, when known (then the lock screen submits by itself).
pub fn length_in(dir: &Path) -> Option<usize> {
    record(dir).and_then(|r| r.length)
}
/// True if `code` is right, or no passcode is set.
pub fn check_in(dir: &Path, code: &str) -> bool {
    match record(dir) {
        None => !enabled_in(dir),
        Some(r) => same(&derive(code, &r.salt, r.rounds), &r.hash),
    }
}
/// Set (`Some`) or remove (`None`) the passcode. Codes are 4-32 digits.
pub fn set_in(dir: &Path, code: Option<&str>) -> std::io::Result<()> {
    let Some(code) = code else {
        return match std::fs::remove_file(file(dir)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    if !(MIN..=MAX).contains(&code.len()) || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "passcode must be 4-32 digits",
        ));
    }
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).map_err(|e| std::io::Error::other(e.to_string()))?;
    let rec = json!({"salt": hex::encode(salt), "rounds": ROUNDS, "length": code.len(),
                     "hash": hex::encode(derive(code, &salt, ROUNDS))});
    crate::paths::write_atomic(&file(dir), rec.to_string().as_bytes(), Some(0o600))
}

pub fn enabled() -> bool {
    enabled_in(&crate::paths::config_dir())
}
pub fn length() -> Option<usize> {
    length_in(&crate::paths::config_dir())
}
pub fn check(code: &str) -> bool {
    check_in(&crate::paths::config_dir(), code)
}
pub fn set(code: Option<&str>) -> std::io::Result<()> {
    set_in(&crate::paths::config_dir(), code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn python_written_file_still_works() {
        // written by ui.py passcode_set('2580') with salt 00..0f (hashlib.pbkdf2_hmac, 120000
        // rounds)
        let d = tempfile::tempdir().unwrap();
        let salt: Vec<u8> = (0u8..16).collect();
        // python3: hashlib.pbkdf2_hmac('sha256', b'2580', bytes(range(16)), 120000).hex()
        let hash = "c2fe56262bc4a409510de1d72c2e4c7a9abc5afbf3007a961fe8e5c87b4e02db";
        std::fs::write(
            file(d.path()),
            format!(
                r#"{{"salt": "{}", "rounds": 120000, "length": 4, "hash": "{hash}"}}"#,
                hex::encode(&salt)
            ),
        )
        .unwrap();
        assert!(enabled_in(d.path()));
        assert_eq!(length_in(d.path()), Some(4));
        assert!(check_in(d.path(), "2580"));
        assert!(!check_in(d.path(), "2581"));
    }

    #[test]
    fn set_check_remove() {
        let d = tempfile::tempdir().unwrap();
        assert!(!enabled_in(d.path()) && check_in(d.path(), "anything"));
        set_in(d.path(), Some("123456")).unwrap();
        assert_eq!(std::fs::metadata(file(d.path())).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(length_in(d.path()), Some(6));
        assert!(check_in(d.path(), "123456") && !check_in(d.path(), "12345"));
        assert!(set_in(d.path(), Some("12a4")).is_err());
        assert!(set_in(d.path(), Some("123")).is_err());
        set_in(d.path(), None).unwrap();
        set_in(d.path(), None).unwrap();
        assert!(!enabled_in(d.path()));
    }

    #[test]
    fn a_corrupt_record_stays_locked() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(file(d.path()), "{half").unwrap();
        assert!(enabled_in(d.path()));
        assert!(!check_in(d.path(), "1234") && !check_in(d.path(), ""));
    }

    #[test]
    fn absurd_rounds_are_refused() {
        let rec = |r: u64| {
            format!(
                r#"{{"salt": "00", "rounds": {r}, "length": 4, "hash": "{}"}}"#,
                "ab".repeat(32)
            )
        };
        assert!(valid(rec(120_000).as_bytes()));
        assert!(!valid(rec(4_294_967_295).as_bytes()) && !valid(rec(0).as_bytes()));
        assert!(!valid(br#"{"salt": "00", "hash": "ab"}"#));
    }
}
