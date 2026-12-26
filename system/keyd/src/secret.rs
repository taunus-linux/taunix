//! 32-byte secrets on disk: the apps' keys and authd's signing seed. One is made only when there
//! is none; a file that is there but wrong is an error, never replaced (what it protects would be
//! lost with it).
use std::io::{Error, ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub fn load_or_create(path: &Path) -> std::io::Result<[u8; 32]> {
    match std::fs::read(path) {
        Ok(b) => <[u8; 32]>::try_from(b.as_slice()).map_err(|_| {
            let what = format!("{}: {} bytes, not 32", path.display(), b.len());
            Error::new(ErrorKind::InvalidData, what)
        }),
        Err(e) if e.kind() == ErrorKind::NotFound => create(path),
        Err(e) => Err(e),
    }
}

fn create(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut secret = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut secret)?;
    let name = path.file_name().ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
    let tmp = path.with_file_name(format!(".{}.tmp", name.to_string_lossy()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(&secret)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)?;
    Ok(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_once_and_never_replaced() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("seed");
        let a = load_or_create(&p).unwrap();
        assert_eq!(load_or_create(&p).unwrap(), a);
        std::fs::write(&p, b"short").unwrap();
        assert!(load_or_create(&p).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"short");
    }
}
