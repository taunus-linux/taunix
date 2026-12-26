//! The folder everything happens below, and what is in its folders.
use crate::{Error, Result};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug)]
pub struct Root {
    /// canonical
    path: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// for display (a name that is not UTF-8 is shown approximately)
    pub name: String,
    /// a folder, or a link to one that may be opened
    pub dir: bool,
    pub link: bool,
    /// a link that leads nowhere, out of the root or to something hidden: shown, not opened
    pub closed: bool,
    pub size: u64,
    /// seconds since 1970
    pub modified: i64,
}

pub(crate) fn hidden(name: &OsStr) -> bool {
    name.as_bytes().first() == Some(&b'.')
}

/// May a new or renamed item be called this?
pub(crate) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\0'])
        && name.len() <= 255
}

impl Root {
    /// The folder to confine to; fails when it does not exist.
    pub fn new(path: &Path) -> Result<Root> {
        Ok(Root { path: path.canonicalize().map_err(|e| Error::io(path, e))? })
    }

    /// The user's home folder; fails without `HOME`.
    pub fn home() -> Result<Root> {
        let home = std::env::var_os("HOME").ok_or_else(|| Error::Io("HOME is not set".into()))?;
        Root::new(Path::new(&home))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Canonical and below the root without anything hidden on the way?
    fn inside(&self, canonical: &Path) -> bool {
        canonical.strip_prefix(&self.path).is_ok_and(|rest| {
            rest.components().all(|c| matches!(c, Component::Normal(n) if !hidden(n)))
        })
    }

    /// An existing folder that may be browsed and written to, as its real path.
    /// `Error::Outside` when it is not below the root or hidden.
    pub fn dir(&self, path: &Path) -> Result<PathBuf> {
        let real = path.canonicalize().map_err(|e| Error::io(path, e))?;
        if !self.inside(&real) {
            return Err(Error::Outside);
        }
        if !real.is_dir() {
            return Err(Error::Io(format!("{}: not a folder", path.display())));
        }
        Ok(real)
    }

    /// An existing item that may be changed: its real folder and its own name (a link stays a
    /// link). The root itself is not one.
    pub fn item(&self, path: &Path) -> Result<PathBuf> {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(Error::Outside);
        };
        if hidden(name) {
            return Err(Error::Outside);
        }
        let item = self.dir(parent)?.join(name);
        item.symlink_metadata().map_err(|e| Error::io(path, e))?;
        if item == self.path {
            return Err(Error::Outside);
        }
        Ok(item)
    }

    /// One item of a listed folder; None when it is gone again meanwhile.
    fn entry(&self, e: &std::fs::DirEntry) -> Option<Entry> {
        let path = e.path();
        let meta = path.symlink_metadata().ok()?;
        let link = meta.file_type().is_symlink();
        let target = if link { path.canonicalize().ok().filter(|t| self.inside(t)) } else { None };
        let seen = target.as_ref().and_then(|t| t.metadata().ok()).unwrap_or_else(|| meta.clone());
        Some(Entry {
            name: e.file_name().to_string_lossy().into_owned(),
            path,
            dir: seen.is_dir(),
            link,
            closed: link && target.is_none(),
            size: seen.len(),
            modified: seen
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64),
        })
    }

    /// Folders first, then by name without regard to case. Hidden names are left out.
    /// Fails like `dir`, or when the folder cannot be read.
    pub fn list(&self, path: &Path) -> Result<Vec<Entry>> {
        let dir = self.dir(path)?;
        let mut all = Vec::new();
        for e in std::fs::read_dir(&dir).map_err(|e| Error::io(&dir, e))? {
            let e = e.map_err(|e| Error::io(&dir, e))?;
            if hidden(&e.file_name()) {
                continue;
            }
            all.extend(self.entry(&e));
        }
        all.sort_by_cached_key(|e| (!e.dir, e.name.to_lowercase(), e.name.clone()));
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn stays_inside_and_hides() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().join("home");
        std::fs::create_dir_all(home.join(".config")).unwrap();
        std::fs::create_dir(home.join("b")).unwrap();
        std::fs::write(home.join("A.txt"), "12345").unwrap();
        std::fs::write(home.join(".secret"), "").unwrap();
        symlink(d.path(), home.join("out")).unwrap();
        symlink(home.join(".config"), home.join("keys")).unwrap();
        symlink(home.join("b"), home.join("in")).unwrap();
        let r = Root::new(&home).unwrap();
        let names: Vec<_> =
            r.list(&home).unwrap().into_iter().map(|e| (e.name, e.dir, e.closed)).collect();
        assert_eq!(
            names,
            [
                ("b".into(), true, false),
                ("in".into(), true, false),
                ("A.txt".into(), false, false),
                ("keys".into(), false, true),
                ("out".into(), false, true)
            ]
        );
        for bad in ["..", ".config", "out", "keys", "b/../.."] {
            assert_eq!(r.list(&home.join(bad)).unwrap_err(), Error::Outside, "{bad}");
        }
        assert!(r.item(&home.join(".secret")).is_err());
        assert!(r.item(r.path()).is_err());
        assert!(r.item(&home.join("out/home")).is_err());
        // the link itself may be handled
        assert!(r.item(&home.join("out")).is_ok());
    }
}
