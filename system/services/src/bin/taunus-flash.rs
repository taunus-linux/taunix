//! taunus-flash <dir>: install a new system image from the running system, then reboot.
//!
//! <dir> (on /data, e.g. /data/update) holds what cargo xtask deploy pushed:
//!   system.img.gz + system.sha256   root filesystem (sha256 of the uncompressed image)
//!   boot.img + boot.sha256          optional: kernel/boot image
//!   device.toml                     optional: the new image's device profile (else installed)
//!   taunus-splash                   optional: the boot screen for the progress (else installed)
//!
//! The root filesystem can't be overwritten while it is in use, so:
//!   1. verify everything, write boot (not mounted) and check it
//!   2. copy this program (static: it needs nothing from the root filesystem) to /run (RAM), stop
//!      every other process (init paused, so nothing comes back), remount / read-only
//!   3. from RAM (`--phase2`): write the image onto the system partition, verify, reboot
//!
//! /data (Wi-Fi, homes, ssh keys) is a separate partition and is not touched; the new image does
//! its first-boot setup again and reuses it. A file <dir>/wipe-data (`cargo xtask deploy
//! --wipe-data`) is not handled here: the new system's taunus-datamount sees it at boot and formats
//! the partition.
//!
//! If anything fails before step 3, nothing has been written to system.
//! Log: /var/log/taunus-flash.log (on /data).
use std::fs::OpenOptions;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::Command;
use taunus_system::flash;

#[path = "taunus-flash/phase2.rs"]
mod phase2;
#[path = "taunus-flash/stage.rs"]
mod stage;
#[path = "taunus-flash/verify.rs"]
mod verify;

const LOG: &str = "/var/log/taunus-flash.log";
const R: &str = "/run/taunus-flash";

fn die(msg: &str) -> ! {
    println!("ABORT: {msg}");
    std::process::exit(1)
}

/// stdout and stderr to the log file.
fn log_to(path: &str) {
    match OpenOptions::new().create(true).append(true).open(path) {
        Ok(f) => unsafe {
            libc::dup2(f.as_raw_fd(), 1);
            libc::dup2(f.as_raw_fd(), 2);
        },
        Err(e) => eprintln!("taunus-flash: no log, {path}: {e}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--phase2") {
        phase2::run(&args[1..]);
    }
    let Some(dir) = args.first() else {
        eprintln!("usage: taunus-flash <dir>");
        std::process::exit(1)
    };
    install(dir)
}

/// The update in `dir`: verify, stage in RAM, hand over to phase 2.
fn install(dir: &str) -> ! {
    log_to(LOG);
    println!("=== {} taunus-flash {dir}", now());
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|e| die(&format!("{dir}: {e}")));
    if !flash::on_data(&dir) {
        die(&format!("{} must be on /data", dir.display()));
    }
    if !taunus_system::mountpoint(Path::new("/data")) {
        die("/data not mounted");
    }
    let (profile_file, profile) = verify::profile(&dir);
    let s = &profile.storage;
    let sys = taunus_system::block::partition(s, &s.system);
    let boot = taunus_system::block::partition(s, &s.boot);
    let (Some(sys), Some(boot)) = (sys, boot) else { die("system/boot partitions not found") };

    // 1. verify
    let gz = dir.join("system.img.gz");
    let (size, want) = verify::system_image(&dir, &gz, &sys);
    verify::write_boot(&dir, &boot);

    // 2. stage in RAM
    let me = stage::copy_self();
    let staged_splash = stage::copy_splash(&dir, profile_file.as_deref());
    stage::stop_system();
    stage::hand_over(&me, staged_splash, &sys, &gz, size, &want)
}

/// The update's /data log gets what phase 2 wrote, then the kernel restarts at once.
fn reboot(rlog: &str) -> ! {
    // the phase's log to the one on /data (/var/log is its own mount, still writable)
    if let (Ok(text), Ok(mut f)) = (std::fs::read(rlog), OpenOptions::new().append(true).open(LOG))
    {
        let _ = f.write_all(&text);
    }
    unsafe { libc::sync() };
    let _ = std::fs::write("/proc/sysrq-trigger", "b");
    unsafe { libc::reboot(libc::RB_AUTOBOOT) };
    loop {
        std::thread::park();
    }
}

fn now() -> String {
    Command::new("date")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}
