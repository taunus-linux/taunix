//! The state file: the clock survives a restart.
use std::io;
use std::path::{Path, PathBuf};
use taunus_clockd::Clock;

fn file() -> PathBuf {
    taunus_core::paths::data_dir().join("clock.json")
}

/// The saved clock; a new one when there is none or it cannot be read.
pub fn load() -> Clock {
    let mut c = read(&file()).unwrap_or_else(|e| {
        eprintln!("taunus-clockd: {}: {e}; starting empty", file().display());
        if let Err(e) = taunus_core::paths::set_aside(&file()) {
            eprintln!("taunus-clockd: {}: not set aside: {e}", file().display());
        }
        Clock::default()
    });
    // a ring cut off by a restart is over
    c.ringing = None;
    c
}

pub fn save(c: &Clock) {
    if let Err(e) = write(&file(), c) {
        eprintln!("taunus-clockd: saving {}: {e}", file().display());
    }
}

/// No file yet is an empty clock; a broken one is an error.
fn read(path: &Path) -> io::Result<Clock> {
    match std::fs::read(path) {
        Ok(b) => Ok(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Clock::default()),
        Err(e) => Err(e),
    }
}

fn write(path: &Path, c: &Clock) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec_pretty(c)?;
    taunus_core::paths::write_atomic(path, &json, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_and_unwritable_files_are_reported() {
        let dir = std::env::temp_dir().join(format!("taunus-clockd-test-{}", std::process::id()));
        let path = dir.join("clock.json");
        assert_eq!(read(&path).unwrap(), Clock::default());
        let clock = Clock { timer_ringtone: "t.ogg".into(), ..Default::default() };
        write(&path, &clock).unwrap();
        assert_eq!(read(&path).unwrap(), clock);
        std::fs::write(&path, "{ half").unwrap();
        assert!(read(&path).is_err());
        // a file where the directory should be
        assert!(write(&path.join("clock.json"), &clock).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
