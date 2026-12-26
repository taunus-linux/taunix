//! The shell's control socket ($XDG_RUNTIME_DIR/taunus-shell.sock): one plain-text command per
//! connection, e.g. "settings wifi", "keyboard toggle", "developer root ask", "lock".
use std::io::Write;
use std::os::unix::net::UnixStream;

/// Send a command to the running shell. False if it is not running.
pub fn send(cmd: &str) -> bool {
    UnixStream::connect(crate::paths::control_socket())
        .and_then(|mut s| s.write_all(cmd.as_bytes()))
        .is_ok()
}
