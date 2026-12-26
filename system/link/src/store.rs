//! /data/link: the device's certificate and key, the companions, whether the device was claimed,
//! and whether phone access is on. Only taunus-linkd reads or writes it.
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use taunus_companion_proto::tls::Identity;

/// Companions not seen for this long are removed.
pub const EXPIRY: u64 = 180 * 24 * 3600;
/// A clock before this (2026-01-01) is not trusted for expiry.
const SANE_CLOCK: u64 = 1_767_225_600;
const MAX_COMPANIONS: usize = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Companion {
    /// SHA-256 of its certificate, hex
    pub id: String,
    pub name: String,
    pub added: u64,
    pub last_seen: u64,
}

pub struct Store {
    dir: PathBuf,
    pub identity: Identity,
    companions: Vec<Companion>,
    claimed: bool,
    access: bool,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Written beside the file and renamed over it, readable by linkd only.
fn write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// None when there is no such file. Any other failure is an error: what cannot be read must not be
/// taken for absent and then replaced.
fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Whether a flag file is there; an error must not count as "no".
fn flag(path: &Path) -> Result<bool, String> {
    path.try_exists().map_err(|e| format!("{}: {e}", path.display()))
}

fn identity(dir: &Path) -> Result<Identity, String> {
    let (cert, key) = (dir.join("cert.der"), dir.join("key.der"));
    match (read(&cert)?, read(&key)?) {
        (Some(cert), Some(key)) if !cert.is_empty() && !key.is_empty() => {
            Ok(Identity { cert, key })
        }
        _ => {
            let id = Identity::generate().map_err(|e| format!("making the device key: {e}"))?;
            write(&key, &id.key)
                .and_then(|()| write(&cert, &id.cert))
                .map_err(|e| format!("{}: {e}", dir.display()))?;
            Ok(id)
        }
    }
}

impl Store {
    pub fn open(dir: &Path) -> Result<Store, String> {
        let identity = identity(dir)?;
        // a broken list must not silently become an empty one that is then saved over it
        let companions = match read(&dir.join("phones.json"))? {
            Some(b) => serde_json::from_slice(&b).map_err(|e| format!("phones.json: {e}"))?,
            None => Vec::new(),
        };
        let (claimed, access) = (flag(&dir.join("claimed"))?, !flag(&dir.join("off"))?);
        Ok(Store { dir: dir.to_path_buf(), identity, companions, claimed, access })
    }

    pub fn companions(&self) -> &[Companion] {
        &self.companions
    }

    pub fn is_companion(&self, id: &str) -> bool {
        self.companions.iter().any(|c| c.id == id)
    }

    pub fn claimed(&self) -> bool {
        self.claimed
    }

    pub fn access(&self) -> bool {
        self.access
    }

    fn save(&self) {
        let data = serde_json::to_vec(&self.companions).unwrap_or_default();
        if let Err(e) = write(&self.dir.join("phones.json"), &data) {
            eprintln!("taunus-linkd: saving the phones: {e}");
        }
    }

    /// False when the list is full.
    pub fn add(&mut self, id: &str, name: &str, now: u64) -> bool {
        self.companions.retain(|c| c.id != id);
        if self.companions.len() >= MAX_COMPANIONS {
            return false;
        }
        self.companions.push(Companion {
            id: id.into(),
            name: name.into(),
            added: now,
            last_seen: now,
        });
        self.save();
        true
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.companions.len();
        self.companions.retain(|c| c.id != id);
        let removed = self.companions.len() != before;
        if removed {
            self.save();
        }
        removed
    }

    /// A companion connected: its name and time (saved once an hour at most).
    pub fn seen(&mut self, id: &str, name: &str, now: u64) {
        let Some(c) = self.companions.iter_mut().find(|c| c.id == id) else { return };
        let new_name = !name.is_empty() && c.name != name;
        if new_name {
            c.name = name.into();
        }
        if new_name || now.abs_diff(c.last_seen) > 3600 {
            c.last_seen = now;
            self.save();
        }
    }

    pub fn expire(&mut self, now: u64) -> Vec<String> {
        if now < SANE_CLOCK {
            return Vec::new();
        }
        let old: Vec<String> = self
            .companions
            .iter()
            .filter(|c| now.saturating_sub(c.last_seen) > EXPIRY)
            .map(|c| c.id.clone())
            .collect();
        for id in &old {
            self.remove(id);
        }
        old
    }

    pub fn claim(&mut self) {
        self.claimed = true;
        if let Err(e) = write(&self.dir.join("claimed"), b"") {
            eprintln!("taunus-linkd: claimed: {e}");
        }
    }

    pub fn set_access(&mut self, on: bool) {
        self.access = on;
        let off = self.dir.join("off");
        let r = if on {
            std::fs::remove_file(&off)
                .or_else(|e| (e.kind() == std::io::ErrorKind::NotFound).then_some(()).ok_or(e))
        } else {
            write(&off, b"")
        };
        if let Err(e) = r {
            eprintln!("taunus-linkd: phone access: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn keeps_key_phones_and_flags() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path()).unwrap();
        assert!(s.access() && !s.claimed() && s.companions().is_empty());
        let fp = s.identity.fingerprint();
        assert!(s.add("aa", "Pixel", SANE_CLOCK));
        s.claim();
        s.set_access(false);
        let s = Store::open(d.path()).unwrap();
        assert!(!s.access() && s.claimed() && s.is_companion("aa"));
        assert_eq!(s.identity.fingerprint(), fp);
        for f in ["key.der", "phones.json"] {
            assert_eq!(
                std::fs::metadata(d.path().join(f)).unwrap().permissions().mode() & 0o777,
                0o600,
                "{f}"
            );
        }
    }

    #[test]
    fn expiry_needs_a_sane_clock() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Store::open(d.path()).unwrap();
        s.add("old", "a", SANE_CLOCK);
        s.add("new", "b", SANE_CLOCK + EXPIRY);
        assert!(s.expire(100).is_empty());
        assert_eq!(s.expire(SANE_CLOCK + EXPIRY + 10), ["old"]);
        assert!(s.is_companion("new"));
    }

    #[test]
    fn a_broken_list_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        Store::open(d.path()).unwrap();
        std::fs::write(d.path().join("phones.json"), "{").unwrap();
        assert!(Store::open(d.path()).is_err());
    }

    #[test]
    fn an_unreadable_certificate_does_not_replace_the_key() {
        let d = tempfile::tempdir().unwrap();
        Store::open(d.path()).unwrap();
        let key = std::fs::read(d.path().join("key.der")).unwrap();
        std::fs::remove_file(d.path().join("cert.der")).unwrap();
        std::fs::create_dir(d.path().join("cert.der")).unwrap();
        assert!(Store::open(d.path()).is_err());
        assert_eq!(std::fs::read(d.path().join("key.der")).unwrap(), key);
    }

    #[test]
    fn an_unreadable_flag_is_an_error() {
        for flag in ["claimed", "off"] {
            let d = tempfile::tempdir().unwrap();
            // a link to itself: there, but it cannot be looked at
            std::os::unix::fs::symlink(flag, d.path().join(flag)).unwrap();
            assert!(Store::open(d.path()).is_err(), "{flag}");
        }
    }
}
