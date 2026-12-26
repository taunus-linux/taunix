//! What the phone that sets the device up asks of a running Setup (docs/COMPANION.md 1.5): who
//! leads, and "end Setup". companiond writes it, Setup looks at it a few times a second. A file in
//! the session's runtime directory, written whole and moved into place: no socket to keep, and
//! nothing here grants anything (the passcode is set in authd's window, and Setup only ends with
//! one).
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Remote {
    /// the phone has the steps, the device only says so
    pub phone_leads: bool,
    /// the phone asks to end Setup
    pub finish: bool,
}

pub fn path() -> PathBuf {
    crate::paths::runtime_dir().join("taunus-setup.json")
}

pub fn read_in(path: &Path) -> Remote {
    let v: serde_json::Value =
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    Remote { phone_leads: v["lead"] == "phone", finish: v["finish"] == true }
}

pub fn write_in(path: &Path, r: Remote) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let lead = if r.phone_leads { "phone" } else { "device" };
    std::fs::write(&tmp, serde_json::json!({"lead": lead, "finish": r.finish}).to_string())?;
    std::fs::rename(tmp, path)
}

pub fn read() -> Remote {
    read_in(&path())
}

/// The phone takes the lead, or the device takes it back.
pub fn set_lead(phone_leads: bool) -> std::io::Result<()> {
    write_in(&path(), Remote { phone_leads, ..read() })
}

pub fn ask_finish() -> std::io::Result<()> {
    write_in(&path(), Remote { finish: true, ..read() })
}

/// Setup starts: nothing is asked of it yet.
pub fn clear() {
    match std::fs::remove_file(path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("taunus: setup link: {e}"),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_is_read() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("setup.json");
        assert_eq!(read_in(&p), Remote::default());
        write_in(&p, Remote { phone_leads: true, finish: false }).unwrap();
        assert_eq!(read_in(&p), Remote { phone_leads: true, finish: false });
        write_in(&p, Remote { phone_leads: false, finish: true }).unwrap();
        assert_eq!(read_in(&p), Remote { phone_leads: false, finish: true });
        std::fs::write(&p, "not json").unwrap();
        assert_eq!(read_in(&p), Remote::default());
    }
}
