//! Root working in a home directory: its owner can plant links there, so the files are touched
//! with the owner's rights only, and a link leads nowhere the owner could not go.
use std::io::{Error, ErrorKind};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Takes this thread's own file rights back.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        unsafe {
            libc::setfsuid(libc::geteuid());
            libc::setfsgid(libc::getegid());
        }
    }
}

/// Run `f` with the file rights of whoever owns `home`. Only this thread; programs started inside
/// `f` do not inherit them.
pub fn as_owner<T>(home: &Path, f: impl FnOnce() -> T) -> std::io::Result<T> {
    let meta = home.symlink_metadata()?;
    if !meta.is_dir() {
        return Err(Error::new(ErrorKind::InvalidInput, "the home is not a directory"));
    }
    let _restore = Restore;
    // the calls report nothing; asking for -1 changes nothing and returns what is set
    let (uid, gid) = unsafe {
        libc::setfsgid(meta.gid());
        libc::setfsuid(meta.uid());
        (libc::setfsuid(u32::MAX) as u32, libc::setfsgid(u32::MAX) as u32)
    };
    if (uid, gid) != (meta.uid(), meta.gid()) {
        return Err(Error::new(ErrorKind::PermissionDenied, "cannot take the owner's rights"));
    }
    Ok(f())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_in_a_directory_only() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(as_owner(d.path(), || 7).unwrap(), 7);
        let link = d.path().join("home");
        std::os::unix::fs::symlink("/", &link).unwrap();
        assert!(as_owner(&link, || ()).is_err());
    }
}
