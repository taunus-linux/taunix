//! Copying one item with its content. Links are copied as links.
use super::Progress;
use crate::{Error, Result};
use std::io::{Read, Write};
use std::os::unix::fs::{symlink, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Job<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a mut dyn FnMut(Progress),
    pub done: u64,
    pub total: u64,
}

/// Bytes of the files below `path` (for the progress bar; what cannot be read counts nothing).
pub fn bytes_below(path: &Path) -> u64 {
    let Ok(m) = path.symlink_metadata() else { return 0 };
    if m.is_dir() {
        std::fs::read_dir(path).map_or(0, |d| d.flatten().map(|e| bytes_below(&e.path())).sum())
    } else if m.is_file() {
        m.len()
    } else {
        0
    }
}

impl Job<'_> {
    /// `to` must not exist.
    pub fn copy(&mut self, from: &Path, to: &Path) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let meta = from.symlink_metadata().map_err(|e| Error::io(from, e))?;
        let kind = meta.file_type();
        if kind.is_symlink() {
            let target = std::fs::read_link(from).map_err(|e| Error::io(from, e))?;
            symlink(target, to).map_err(|e| Error::io(to, e))
        } else if kind.is_dir() {
            std::fs::create_dir(to).map_err(|e| Error::io(to, e))?;
            for e in std::fs::read_dir(from).map_err(|e| Error::io(from, e))? {
                let e = e.map_err(|e| Error::io(from, e))?;
                self.copy(&e.path(), &to.join(e.file_name()))?;
            }
            // last: a folder without write permission could not be filled
            std::fs::set_permissions(to, meta.permissions()).map_err(|e| Error::io(to, e))
        } else if kind.is_file() {
            self.file(from, to, &meta)
        } else {
            Err(Error::Special(from.file_name().unwrap_or_default().to_string_lossy().into_owned()))
        }
    }

    fn file(&mut self, from: &Path, to: &Path, meta: &std::fs::Metadata) -> Result<()> {
        // not through a link that took its place meanwhile, and never waiting for a pipe
        let mut input = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(from)
            .map_err(|e| Error::io(from, e))?;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(to)
            .map_err(|e| Error::io(to, e))?;
        let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let n = input.read(&mut buf).map_err(|e| Error::io(from, e))?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n]).map_err(|e| Error::io(to, e))?;
            self.done += n as u64;
            (self.progress)(Progress {
                done: self.done,
                total: self.total.max(self.done),
                name: &name,
            });
        }
        output.set_permissions(meta.permissions()).map_err(|e| Error::io(to, e))?;
        // the time is a nicety: a file system that cannot keep it does not fail the copy
        if let Ok(t) = meta.modified() {
            let _ = output.set_modified(t);
        }
        Ok(())
    }
}
