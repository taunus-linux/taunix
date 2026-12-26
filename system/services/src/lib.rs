//! Taunus system services, run as root (one binary each, src/bin): taunus-hwd (hardware keys,
//! power), taunus-usb (USB gadget), taunus-datamount (/data), taunus-firstboot, taunus-flash
//! (system update), taunus-updated (over-the-air updates), resolvconf, and the poweroff / reboot
//! commands. The logic worth testing lives here; device facts come from taunus-device.
pub mod block;
pub mod datamount;
pub mod flash;
pub mod hwd;
pub mod owner;
pub mod power;
pub mod quiesce;
pub mod refresh;
pub mod rename;
pub mod resolv;
pub mod update;

use std::io::Write;
use std::path::Path;

/// The user the session (labwc, the shell, the apps) runs as.
pub const SESSION_USER: &str = "pad";
/// /init and taunus-firstboot write a percentage here; the boot screen shows it.
pub const PROGRESS_FILE: &str = "/run/taunus-progress";

/// A line to the kernel log (the only log before OpenRC) and to stdout.
pub fn log(tag: &str, msg: &str) {
    if let Ok(mut k) = std::fs::OpenOptions::new().write(true).open("/dev/kmsg") {
        let _ = writeln!(k, "{tag}: {msg}");
    }
    println!("{tag}: {msg}");
}

/// The device profile, or the end of the program with the reason.
pub fn profile(tag: &str) -> &'static taunus_device::Profile {
    match taunus_device::get() {
        Ok(p) => p,
        Err(e) => {
            log(tag, &e.to_string());
            std::process::exit(1)
        }
    }
}

/// (uid, gid, home) of `user` in a passwd file's text.
pub fn passwd_entry(passwd: &str, user: &str) -> Option<(u32, u32, String)> {
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 7 && f[0] == user)
            .then(|| Some((f[2].parse().ok()?, f[3].parse().ok()?, f[5].to_string())))?
    })
}

/// (uid, gid, home) of `user` on this system.
pub fn user(user: &str) -> Option<(u32, u32, String)> {
    passwd_entry(&std::fs::read_to_string("/etc/passwd").ok()?, user)
}

/// Is `path` a mount point (in /proc/self/mountinfo)?
pub fn mountpoint(path: &Path) -> bool {
    let want = path.to_string_lossy();
    std::fs::read_to_string("/proc/self/mountinfo")
        .map(|m| m.lines().any(|l| l.split(' ').nth(4).is_some_and(|p| unescape_mount(p) == want)))
        .unwrap_or(false)
}

/// mountinfo escapes spaces and the like as \040.
fn unescape_mount(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// mount(2); `fstype` None for bind and remount.
pub fn mount(
    src: Option<&str>,
    target: &str,
    fstype: Option<&str>,
    flags: libc::c_ulong,
    data: Option<&str>,
) -> std::io::Result<()> {
    use std::ffi::CString;
    let c = |s: &str| {
        CString::new(s).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))
    };
    let src = src.map(c).transpose()?;
    let target = c(target)?;
    let fstype = fstype.map(c).transpose()?;
    let data = data.map(c).transpose()?;
    let p = |o: &Option<CString>| o.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
    let r = unsafe {
        libc::mount(p(&src), target.as_ptr(), p(&fstype), flags, p(&data) as *const libc::c_void)
    };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// umount(2).
pub fn umount(target: &str) -> std::io::Result<()> {
    let t = std::ffi::CString::new(target)
        .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    if unsafe { libc::umount(t.as_ptr()) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Run a program, its output to ours; true when it succeeded. Logged like `set -x`, failures too.
pub fn run(argv: &[&str]) -> bool {
    println!("+ {}", argv.join(" "));
    match status(argv) {
        Ok(()) => true,
        Err(why) => {
            println!("{why}");
            false
        }
    }
}

/// Why running `argv` did not succeed: it did not start, or how it ended.
fn status(argv: &[&str]) -> Result<(), String> {
    match std::process::Command::new(argv[0]).args(&argv[1..]).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{}: {s}", argv[0])),
        Err(e) => Err(format!("{}: {e}", argv[0])),
    }
}

/// For a step the program goes on without: log what failed and why.
pub fn log_failure<T>(tag: &str, what: &str, result: std::io::Result<T>) {
    if let Some(msg) = failure(what, result) {
        log(tag, &msg);
    }
}

fn failure<T>(what: &str, result: std::io::Result<T>) -> Option<String> {
    result.err().map(|e| format!("{what}: {e}"))
}

/// Write `text` to a file, the whole of it or nothing (tmp + rename).
pub fn write_atomic(path: &Path, text: &[u8], mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("tmp");
    // a fresh file: a leftover tmp (other mode, a link) must not be reused
    match std::fs::remove_file(&tmp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    {
        let mut f =
            std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
        f.write_all(text)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwd() {
        let p = "root:x:0:0:root:/root:/bin/sh\npad:x:1000:1000:Linux User,,,:/home/pad:/bin/sh\n";
        assert_eq!(passwd_entry(p, "pad"), Some((1000, 1000, "/home/pad".into())));
        assert_eq!(passwd_entry(p, "pa"), None);
        assert_eq!(passwd_entry("pad:x:a:1000::/h:/bin/sh", "pad"), None);
    }

    #[test]
    fn failures_say_what_and_why() {
        assert_eq!(status(&["true"]), Ok(()));
        assert!(status(&["false"]).unwrap_err().starts_with("false: exit status"));
        assert!(status(&["/nonexistent/x"]).unwrap_err().starts_with("/nonexistent/x: "));
        assert_eq!(failure("a", Ok(())), None);
        let err: std::io::Result<()> = Err(std::io::Error::other("no"));
        assert_eq!(failure("a", err), Some("a: no".into()));
    }

    #[test]
    fn mountinfo_escapes() {
        assert_eq!(unescape_mount("/mnt/a\\040b"), "/mnt/a b");
        assert_eq!(unescape_mount("/data"), "/data");
        assert_eq!(unescape_mount("/x\\"), "/x\\");
    }
}
