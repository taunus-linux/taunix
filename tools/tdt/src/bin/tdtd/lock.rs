//! Is the device locked? Release builds serve nothing but `info` then.
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use crate::root_mode;

/// The session user (whose shell knows whether the device is locked).
const SESSION_USER: &str = "pad";

/// The lock state in the shell's `state` reply (`lock locked|unlocked`).
fn lock_state(reply: &str) -> Option<bool> {
    reply.lines().find_map(|l| match l.strip_prefix("lock ")?.trim() {
        "locked" => Some(true),
        "unlocked" => Some(false),
        _ => None,
    })
}

/// The shell's control socket: in our runtime dir (user daemon; the tests' root daemon), or the
/// session user's (the root daemon as a service has none).
fn shell_socket() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_RUNTIME_DIR") {
        return Some(PathBuf::from(d).join("taunus-shell.sock"));
    }
    if !root_mode() {
        return None;
    }
    let name = std::ffi::CString::new(SESSION_USER).ok()?;
    let pw = unsafe { libc::getpwnam(name.as_ptr()) };
    if pw.is_null() {
        return None;
    }
    Some(PathBuf::from(format!("/run/user/{}/taunus-shell.sock", unsafe { (*pw).pw_uid })))
}

/// Is the device locked? Asks the shell (its control socket); None when it cannot tell.
pub(crate) fn device_locked() -> Option<bool> {
    let p = shell_socket()?;
    let mut s = UnixStream::connect(p).ok()?;
    s.write_all(b"state").ok()?;
    s.shutdown(std::net::Shutdown::Write).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    lock_state(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_line() {
        assert_eq!(
            lock_state("state home under home\nlock locked\nwindow a [] \"x\"\n"),
            Some(true)
        );
        assert_eq!(lock_state("state app under app\nlock unlocked\n"), Some(false));
        // an older shell without the line: cannot tell
        assert_eq!(lock_state("state home under home\n"), None);
        assert_eq!(lock_state(""), None);
    }
}
