//! The running Settings app's socket (one instance; see taunus-settings' instance.rs).
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

pub fn socket() -> std::path::PathBuf {
    crate::paths::runtime_dir().join("taunus-settings.sock")
}

/// Shell side: tell Settings about a volume button; true when its Sound page shows the change.
pub fn send_volume(v: f32) -> bool {
    let Ok(mut s) = UnixStream::connect(socket()) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(300)));
    if s.write_all(format!("@volume {v}").as_bytes()).is_err()
        || s.shutdown(std::net::Shutdown::Write).is_err()
    {
        return false;
    }
    let mut r = String::new();
    let _ = s.read_to_string(&mut r);
    r.trim() == "1"
}
