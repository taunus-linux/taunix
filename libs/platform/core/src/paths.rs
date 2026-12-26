//! Where things live. Everything honours XDG_CONFIG_HOME / XDG_RUNTIME_DIR like the Python UI did.
use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// ~/.config
pub fn xdg_config() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"))
}

/// ~/.config/taunus (settings.json, passcode, tdt-authorized, ...)
pub fn config_dir() -> PathBuf {
    xdg_config().join("taunus")
}

/// ~/.cache/taunus
pub fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache"))
        .join("taunus")
}

/// ~/.local/share/taunus (bigger user data: language models, chat history)
pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"))
        .join("taunus")
}

/// ~/Pictures
pub fn pictures_dir() -> PathBuf {
    home().join("Pictures")
}

/// ~/Pictures/Screenshots (the shell saves them there)
pub fn screenshots_dir() -> PathBuf {
    pictures_dir().join("Screenshots")
}

/// ~/Pictures/Backgrounds (the user's own background pictures)
pub fn backgrounds_dir() -> PathBuf {
    pictures_dir().join("Backgrounds")
}

/// The background collections: the folders in the Backgrounds folder, by name. The pictures lying
/// in the Backgrounds folder itself are the collection "".
pub fn background_collections() -> Vec<String> {
    let mut list: Vec<String> = std::fs::read_dir(backgrounds_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    list.sort();
    list
}

/// The folder of collection `name` ("" the Backgrounds folder); a name that is no collection gives
/// that folder too.
pub fn collection_dir(name: &str) -> PathBuf {
    if !name.is_empty() && background_collections().iter().any(|c| c == name) {
        backgrounds_dir().join(name)
    } else {
        backgrounds_dir()
    }
}

/// The picture folders, there from the first start so Files and the file chooser show them.
pub fn create_picture_dirs() {
    for dir in [screenshots_dir(), backgrounds_dir()] {
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("{}: {e}", dir.display());
        }
    }
}

/// $XDG_RUNTIME_DIR (or /tmp)
pub fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// There while a guest phone is connected (written by the shell): the assistant's tools leave
/// security settings alone.
pub fn guest_marker() -> PathBuf {
    runtime_dir().join("taunus-guest")
}

/// The shell's control socket.
pub fn control_socket() -> PathBuf {
    runtime_dir().join("taunus-shell.sock")
}

/// Write `data` to `path` atomically (tmp file + rename), creating the directory.
pub fn write_atomic(path: &std::path::Path, data: &[u8], mode: Option<u32>) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    // a fresh file: a leftover tmp (other mode, a link) must not be reused
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    if let Some(m) = mode {
        o.mode(m);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// Move a file that cannot be read out of the way, to `<path>.broken` (or `.broken1`, ...), so
/// that the next save does not overwrite what may still be recovered from it.
pub fn set_aside(path: &std::path::Path) -> std::io::Result<PathBuf> {
    for n in 0.. {
        let mut to = path.as_os_str().to_owned();
        to.push(if n == 0 { ".broken".to_string() } else { format!(".broken{n}") });
        let to = PathBuf::from(to);
        if to.symlink_metadata().is_err() {
            std::fs::rename(path, &to)?;
            return Ok(to);
        }
    }
    unreachable!("there is a free name")
}

/// One copy per session: a lock on `<runtime dir>/<name>.lock`, held while the returned file is
/// open. None when another copy holds it (also when two start at the same time, which a connect
/// check alone misses).
pub fn only_instance(name: &str) -> std::io::Result<Option<std::fs::File>> {
    only_instance_in(&runtime_dir(), name)
}

/// Hold `<runtime dir>/<name>.lock` while the returned file is open, waiting for whoever has it:
/// one change at a time across programs.
pub fn lock(name: &str) -> std::io::Result<std::fs::File> {
    lock_in(&runtime_dir(), name)
}

fn lock_in(dir: &std::path::Path, name: &str) -> std::io::Result<std::fs::File> {
    let f = lock_file(dir, name)?;
    flock(&f, libc::LOCK_EX)?;
    Ok(f)
}

fn lock_file(dir: &std::path::Path, name: &str) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join(format!("{name}.lock")))
}

fn flock(f: &std::fs::File, how: libc::c_int) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    match unsafe { libc::flock(f.as_raw_fd(), how) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

fn only_instance_in(dir: &std::path::Path, name: &str) -> std::io::Result<Option<std::fs::File>> {
    let f = lock_file(dir, name)?;
    match flock(&f, libc::LOCK_EX | libc::LOCK_NB) {
        Ok(()) => Ok(Some(f)),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_stale_tmp_does_not_lend_its_mode() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("secret");
        let tmp = d.path().join("secret.tmp");
        std::fs::write(&tmp, "old").unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_atomic(&p, b"new", Some(0o600)).unwrap();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        assert!(!tmp.exists());
    }

    #[test]
    fn set_aside_keeps_every_copy() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.json");
        for (content, name) in [("one", "a.json.broken"), ("two", "a.json.broken1")] {
            std::fs::write(&p, content).unwrap();
            assert_eq!(set_aside(&p).unwrap(), d.path().join(name));
            assert!(!p.exists());
        }
        assert_eq!(std::fs::read(d.path().join("a.json.broken")).unwrap(), b"one");
        assert!(set_aside(&p).is_err());
    }

    #[test]
    fn a_lock_waits_for_its_holder() {
        let d = tempfile::tempdir().unwrap();
        let held = lock_in(d.path(), "x").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = d.path().to_path_buf();
        let other = std::thread::spawn(move || tx.send(lock_in(&dir, "x").map(drop).is_ok()));
        assert!(rx.recv_timeout(std::time::Duration::from_millis(100)).is_err());
        drop(held);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap());
        other.join().unwrap().unwrap();
    }

    #[test]
    fn only_one_instance() {
        let d = tempfile::tempdir().unwrap();
        let a = only_instance_in(d.path(), "x").unwrap();
        assert!(a.is_some());
        assert!(only_instance_in(d.path(), "x").unwrap().is_none());
        drop(a);
        assert!(only_instance_in(d.path(), "x").unwrap().is_some());
    }
}
