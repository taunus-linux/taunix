//! New folder, rename, delete.
use crate::root::{valid_name, Root};
use crate::{Error, Result};
use std::path::{Path, PathBuf};

/// Makes the folder `name` in `dir` and returns its path. `Error::BadName`, `Outside`, `Exists` or
/// `Io`.
pub fn mkdir(root: &Root, dir: &Path, name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        return Err(Error::BadName);
    }
    let new = root.dir(dir)?.join(name);
    std::fs::create_dir(&new).map_err(|e| Error::io(&new, e))?;
    Ok(new)
}

/// Gives `item` the new name, never replacing anything, and returns its path. Errors as `mkdir`.
pub fn rename(root: &Root, item: &Path, name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        return Err(Error::BadName);
    }
    let from = root.item(item)?;
    let to = from.with_file_name(name);
    if from != to {
        rename_new(&from, &to).map_err(|e| Error::io(&to, e))?;
    }
    Ok(to)
}

/// Rename that never replaces: `AlreadyExists` if something is there.
pub(crate) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = |p: &Path| {
        std::ffi::CString::new(p.as_os_str().as_bytes())
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))
    };
    let (a, b) = (c_path(from)?, c_path(to)?);
    const NOREPLACE: libc::c_uint = 1;
    // SAFETY: two NUL-terminated paths
    let r = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            NOREPLACE,
        )
    };
    if r == 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    // a file system without the flag
    if matches!(e.raw_os_error(), Some(libc::EINVAL) | Some(libc::ENOSYS))
        && to.symlink_metadata().is_err()
    {
        return std::fs::rename(from, to);
    }
    Err(e)
}

/// A link is removed, never what it points to.
pub(crate) fn remove(path: &Path) -> std::io::Result<()> {
    if path.symlink_metadata()?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Deletes files and whole folders; links only as links. Nothing goes if one item is refused; a
/// failure while deleting stops there.
pub fn delete(root: &Root, items: &[PathBuf]) -> Result<()> {
    // all checked before the first one goes
    let items: Vec<PathBuf> = items.iter().map(|i| root.item(i)).collect::<Result<_>>()?;
    for i in items {
        remove(&i).map_err(|e| Error::io(&i, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_rename_delete() {
        let d = tempfile::tempdir().unwrap();
        let r = Root::new(d.path()).unwrap();
        let a = mkdir(&r, d.path(), "a").unwrap();
        assert_eq!(mkdir(&r, d.path(), "a"), Err(Error::Exists("a".into())));
        for bad in ["", " ", ".x", "..", "x/y"] {
            assert_eq!(mkdir(&r, d.path(), bad), Err(Error::BadName), "{bad:?}");
            assert_eq!(rename(&r, &a, bad), Err(Error::BadName), "{bad:?}");
        }
        std::fs::write(d.path().join("f"), "keep").unwrap();
        assert_eq!(rename(&r, &a, "f"), Err(Error::Exists("f".into())));
        let b = rename(&r, &a, "b").unwrap();
        assert!(b.is_dir() && !a.exists());
        // deleting a link keeps its target
        std::os::unix::fs::symlink(d.path().join("f"), b.join("l")).unwrap();
        delete(&r, std::slice::from_ref(&b)).unwrap();
        assert!(!b.exists());
        assert_eq!(std::fs::read_to_string(d.path().join("f")).unwrap(), "keep");
        assert_eq!(delete(&r, &[d.path().to_path_buf()]), Err(Error::Outside));
    }
}
