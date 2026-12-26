//! Phase 1's end: what phase 2 and the boot screen need goes to RAM, everything else stops and /
//! becomes read-only.
use crate::{die, reboot, LOG, R};
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use taunus_system::flash::{self, IO_FILE};
use taunus_system::quiesce;

/// This program, in RAM.
pub fn copy_self() -> PathBuf {
    let r = Path::new(R);
    let _ = std::fs::remove_dir_all(r);
    std::fs::create_dir_all(r).unwrap_or_else(|e| die(&format!("{R}: {e}")));
    let me =
        std::fs::read("/proc/self/exe").unwrap_or_else(|e| die(&format!("/proc/self/exe: {e}")));
    if !flash::is_static_elf(&me) {
        die("taunus-flash is not statically linked: it cannot run while the system is overwritten");
    }
    let me_r = r.join("taunus-flash");
    write_exec(&me_r, &me);
    me_r
}

/// The boot screen and what it needs, to RAM; false when it cannot be shown.
pub fn copy_splash(dir: &Path, profile_file: Option<&Path>) -> bool {
    let r = Path::new(R);
    // the boot screen shows the progress while the partition is written (it runs from RAM too; the
    // one that came with the update, if any: the installed one may be older)
    let splash = [dir.join("taunus-splash"), PathBuf::from("/usr/local/sbin/taunus-splash")]
        .into_iter()
        .find(|p| p.exists());
    let ld = std::fs::read_dir("/lib").ok().and_then(|d| {
        d.flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("ld-musl-")))
    });
    match (splash, ld) {
        (Some(sp), Some(ld)) if Path::new("/usr/lib/libgcc_s.so.1").exists() => {
            std::fs::copy(&sp, r.join("taunus-splash")).is_ok()
                && std::fs::copy(&ld, r.join("ld")).is_ok()
                && std::fs::copy("/usr/lib/libgcc_s.so.1", r.join("libgcc_s.so.1")).is_ok()
                && profile_file.is_some_and(|p| std::fs::copy(p, r.join("device.toml")).is_ok())
        }
        _ => false,
    }
}

/// Stop every process and remount / read-only.
pub fn stop_system() {
    println!("stopping services");
    // first: or init logs "pad" in again as soon as the session is gone
    quiesce::pause_init();
    let _ = Command::new("pkill").args(["-u", taunus_system::SESSION_USER]).status();
    for s in ["avahi-daemon", "iwd", "chronyd", "seatd", "dbus", "udev", "syslog"] {
        let _ = Command::new("rc-service").args(["-q", s, "stop"]).stderr(Stdio::null()).status();
    }
    let left = quiesce::stop_all();
    if !left.is_empty() {
        println!("still running: {left:?}");
    }
    unsafe { libc::sync() };
    if let Err(e) = taunus_system::mount(None, "/", None, libc::MS_REMOUNT | libc::MS_RDONLY, None)
    {
        println!("remount ro failed ({e}), forcing emergency read-only remount of all filesystems");
        if let Ok(log) = std::fs::read(LOG) {
            let _ = std::fs::write("/dev/kmsg", &log[log.len().saturating_sub(4000)..]);
        }
        let _ = std::fs::write("/proc/sysrq-trigger", "u");
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

/// 3. from RAM only
pub fn hand_over(
    me_r: &Path,
    staged_splash: bool,
    sys: &Path,
    gz: &Path,
    size: u64,
    want: &str,
) -> ! {
    let r = Path::new(R);
    println!("/ is read-only, handing over to {}", me_r.display());
    unsafe { libc::sync() };
    // the session is gone: the framebuffer is ours
    let _ = std::fs::write(IO_FILE, "0 0\n");
    if staged_splash {
        let _ = Command::new(r.join("ld"))
            .args(["--library-path", R])
            .arg(r.join("taunus-splash"))
            .args(["--update", &size.to_string()])
            .env(taunus_device::ENV, r.join("device.toml"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    let e =
        Command::new(me_r).arg("--phase2").arg(sys).arg(gz).arg(size.to_string()).arg(want).exec();
    // nothing written, but nothing is running any more either: start the old system again
    println!("{}: {e}", me_r.display());
    reboot(&format!("{R}/log"))
}

fn write_exec(p: &Path, data: &[u8]) {
    use std::os::unix::fs::OpenOptionsExt;
    let w = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o755)
        .open(p)
        .and_then(|mut f| f.write_all(data));
    if let Err(e) = w {
        die(&format!("{}: {e}", p.display()));
    }
}
