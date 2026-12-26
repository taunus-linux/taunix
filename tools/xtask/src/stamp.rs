//! "Did the inputs change since this step last succeeded?": a hash of files, kept per step in
//! $BASE/xtask.
use crate::run::Result;
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// A hash over names, permissions and contents.
#[derive(Default)]
pub struct Hash(Sha256);

impl Hash {
    pub fn text(&mut self, s: &str) -> &mut Self {
        self.0.update((s.len() as u64).to_le_bytes());
        self.0.update(s.as_bytes());
        self
    }

    /// A file, a link (its target) or a whole directory (without `target` and `__pycache__`).
    /// Missing is a value too.
    pub fn path(&mut self, p: &Path) -> Result<&mut Self> {
        let fail = |e: std::io::Error| format!("{}: {e}", p.display());
        let Ok(m) = std::fs::symlink_metadata(p) else {
            return Ok(self.text("missing"));
        };
        if m.is_symlink() {
            let to = std::fs::read_link(p).map_err(fail)?;
            self.text("link").text(&to.to_string_lossy());
        } else if m.is_dir() {
            let mut names: Vec<_> = std::fs::read_dir(p)
                .map_err(fail)?
                .collect::<std::io::Result<_>>()
                .map_err(fail)?;
            names.sort_by_key(|e| e.file_name());
            for e in names {
                let n = e.file_name().to_string_lossy().into_owned();
                if n != "target" && n != "__pycache__" {
                    self.text(&n).path(&e.path())?;
                }
            }
            self.text("end");
        } else {
            let mut f = std::fs::File::open(p).map_err(fail)?;
            self.text("file").text(&format!("{:o} {}", m.permissions().mode() & 0o7777, m.len()));
            std::io::copy(&mut f, &mut self.0).map_err(fail)?;
        }
        Ok(self)
    }

    pub fn finish(&self) -> String {
        self.0.clone().finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

pub struct Stamps(PathBuf);

impl Stamps {
    pub fn new(base: &Path) -> Stamps {
        Stamps(base.join("xtask"))
    }

    pub fn same(&self, step: &str, hash: &str) -> bool {
        std::fs::read_to_string(self.0.join(step)).is_ok_and(|s| s == hash)
    }

    /// Only after the step succeeded.
    pub fn save(&self, step: &str, hash: &str) -> Result<()> {
        let p = self.0.join(step);
        std::fs::create_dir_all(&self.0)
            .and_then(|_| std::fs::write(&p, hash))
            .map_err(|e| format!("{}: {e}", p.display()))
    }

    pub fn forget(&self, step: &str) {
        let _ = std::fs::remove_file(self.0.join(step));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(p: &Path) -> String {
        Hash::default().path(p).unwrap().finish()
    }

    #[test]
    fn changes_are_seen() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a"), "1").unwrap();
        let first = of(d.path());
        std::fs::create_dir(d.path().join("target")).unwrap();
        std::fs::write(d.path().join("target/x"), "build output").unwrap();
        assert_eq!(of(d.path()), first);
        std::fs::write(d.path().join("a"), "2").unwrap();
        let second = of(d.path());
        assert_ne!(second, first);
        std::fs::set_permissions(d.path().join("a"), std::fs::Permissions::from_mode(0o711))
            .unwrap();
        assert_ne!(of(d.path()), second);
        std::fs::rename(d.path().join("a"), d.path().join("b")).unwrap();
        assert_ne!(of(d.path()), second);
    }

    #[test]
    fn saved_stamps() {
        let d = tempfile::tempdir().unwrap();
        let s = Stamps::new(d.path());
        assert!(!s.same("x", "h"));
        s.save("x", "h").unwrap();
        assert!(s.same("x", "h") && !s.same("x", "other"));
        s.forget("x");
        assert!(!s.same("x", "h"));
    }
}
