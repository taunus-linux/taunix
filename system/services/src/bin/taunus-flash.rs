//! taunus-flash <dir>: install a new system image from the running system, then reboot.
//!
//! <dir> (on /data, e.g. /data/update) holds what cargo xtask deploy pushed:
//!   system.img.gz + system.sha256   root filesystem (sha256 of the uncompressed image)
//!   boot.img + boot.sha256          optional: kernel/boot image
//!   device.toml                     optional: the new image's device profile (else the installed one)
//!   taunus-splash                   optional: the boot screen to show the progress with (else the installed one)
//!
//! The root filesystem can't be overwritten while it is in use, so:
//!   1. verify everything, write boot (not mounted) and check it
//!   2. copy this program (static: it needs nothing from the root filesystem) to /run (RAM), stop every other
//!      process (init paused, so nothing comes back), remount / read-only
//!   3. from RAM (`--phase2`): write the image onto the system partition, verify, reboot
//! /data (Wi-Fi, homes, ssh keys) is a separate partition and is not touched; the new image does its first-boot
//! setup again and reuses it. A file <dir>/wipe-data (`cargo xtask deploy --wipe-data`) is not handled here: the new
//! system's taunus-datamount sees it at boot and formats the partition.
//! If anything fails before step 3, nothing has been written to system.
//! Log: /var/log/taunus-flash.log (on /data).
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use taunus_system::flash::{self, IO_FILE, PROGRESS_FILE};
use taunus_system::quiesce;

const LOG: &str = "/var/log/taunus-flash.log";
const R: &str = "/run/taunus-flash";

fn die(msg: &str) -> ! {
    println!("ABORT: {msg}");
    std::process::exit(1)
}

/// stdout and stderr to the log file.
fn log_to(path: &str) {
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(path) {
        unsafe {
            libc::dup2(f.as_raw_fd(), 1);
            libc::dup2(f.as_raw_fd(), 2);
        }
    }
}

fn read_sum(p: &Path) -> String {
    let t = std::fs::read_to_string(p).unwrap_or_else(|e| die(&format!("{}: {e}", p.display())));
    flash::parse_sum(&t).unwrap_or_else(|| die(&format!("{}: no sha256", p.display())))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--phase2") {
        phase2(&args[1..]);
    }
    let Some(dir) = args.first() else {
        eprintln!("usage: taunus-flash <dir>");
        std::process::exit(1)
    };
    log_to(LOG);
    println!("=== {} taunus-flash {dir}", now());
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|e| die(&format!("{dir}: {e}")));
    if !flash::on_data(&dir) {
        die(&format!("{} must be on /data", dir.display()));
    }
    if !taunus_system::mountpoint(Path::new("/data")) {
        die("/data not mounted");
    }
    // the profile of the image being installed, when the update brought it (an older system may have none)
    let profile_file = [dir.join("device.toml"), PathBuf::from(taunus_device::PATH)]
        .into_iter()
        .find(|p| p.exists());
    let profile = profile_file
        .as_deref()
        .ok_or_else(|| "no device profile".to_string())
        .and_then(|p| taunus_device::Profile::load(p).map_err(|e| e.to_string()))
        .unwrap_or_else(|e| die(&e));
    let s = &profile.storage;
    let sys = taunus_system::block::partition(s, &s.system);
    let boot = taunus_system::block::partition(s, &s.boot);
    let (Some(sys), Some(boot)) = (sys, boot) else { die("system/boot partitions not found") };

    // 1. verify
    let want = read_sum(&dir.join("system.sha256"));
    let gz = dir.join("system.img.gz");
    let mut f = File::open(&gz).unwrap_or_else(|e| die(&format!("{}: {e}", gz.display())));
    let gzsize = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut tail = [0u8; 4];
    if f.seek(SeekFrom::End(-4)).and_then(|_| f.read_exact(&mut tail)).is_err() {
        die("system.img.gz is too short");
    }
    let part_size = taunus_system::block::size(&sys)
        .unwrap_or_else(|e| die(&format!("{}: {e}", sys.display())));
    let size = flash::check_image(&tail, part_size).unwrap_or_else(|e| die(&e));
    let _ = f.seek(SeekFrom::Start(0));
    // one pass unpacks and checksums it (a corrupt file fails here too); the shell's update popup shows the progress
    let _ = std::fs::write(PROGRESS_FILE, "0\n");
    let mut shown = 0;
    let got = flash::unpack(std::io::BufReader::with_capacity(1 << 20, f), None, |c, _| {
        let p = flash::percent(c, gzsize);
        if p != shown {
            shown = p;
            let _ = std::fs::write(PROGRESS_FILE, format!("{p}\n"));
        }
    });
    let (got, n) = got.unwrap_or_else(|e| die(&format!("system.img.gz corrupt: {e}")));
    let _ = std::fs::write(PROGRESS_FILE, "100\n");
    if got != want || n != size {
        die(&format!("system image sha256 mismatch ({got}, {n} bytes)"));
    }
    println!("system image ok: {size} bytes, {want}");

    let bimg = dir.join("boot.img");
    if bimg.exists() {
        let bwant = read_sum(&dir.join("boot.sha256"));
        let data = std::fs::read(&bimg).unwrap_or_else(|e| die(&format!("boot.img: {e}")));
        if flash::sha_prefix(&data[..], data.len() as u64, |_| {}).ok().as_deref()
            != Some(bwant.as_str())
        {
            die("boot.img sha256 mismatch");
        }
        let w = OpenOptions::new().write(true).open(&boot).and_then(|mut b| {
            b.write_all(&data)?;
            b.sync_all()
        });
        if let Err(e) = w {
            die(&format!("writing {}: {e}", boot.display()));
        }
        let back = File::open(&boot).and_then(|b| flash::sha_prefix(b, data.len() as u64, |_| {}));
        if back.ok().as_deref() != Some(bwant.as_str()) {
            die("boot write verify failed");
        }
        println!("boot written and verified");
    }

    // 2. stage in RAM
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
    // the boot screen shows the progress while the partition is written (it runs from RAM too; the one that came
    // with the update, if any: the installed one may be older)
    let splash = [dir.join("taunus-splash"), PathBuf::from("/usr/local/sbin/taunus-splash")]
        .into_iter()
        .find(|p| p.exists());
    let ld = std::fs::read_dir("/lib").ok().and_then(|d| {
        d.flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("ld-musl-")))
    });
    let staged_splash = match (splash, ld) {
        (Some(sp), Some(ld)) if Path::new("/usr/lib/libgcc_s.so.1").exists() => {
            let ok = std::fs::copy(&sp, r.join("taunus-splash")).is_ok()
                && std::fs::copy(&ld, r.join("ld")).is_ok()
                && std::fs::copy("/usr/lib/libgcc_s.so.1", r.join("libgcc_s.so.1")).is_ok()
                && profile_file
                    .as_ref()
                    .is_some_and(|p| std::fs::copy(p, r.join("device.toml")).is_ok());
            ok
        }
        _ => false,
    };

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
    // 3. from RAM only
    let e = Command::new(&me_r)
        .arg("--phase2")
        .arg(&sys)
        .arg(&gz)
        .arg(size.to_string())
        .arg(&want)
        .exec();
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

/// Write the image, read it back, reboot. Runs from /run only: / is read-only and being overwritten.
fn phase2(a: &[String]) -> ! {
    let rlog = format!("{R}/log");
    log_to(&rlog);
    let (Some(sys), Some(gz), Some(size), Some(want)) =
        (a.first(), a.get(1), a.get(2).and_then(|s| s.parse::<u64>().ok()), a.get(3))
    else {
        // nothing written: start the old system again
        println!("phase2: bad arguments {a:?}");
        reboot(&rlog)
    };
    println!("phase2: writing {sys}");
    let mut ok = false;
    for attempt in 1..=2 {
        let r = write_image(sys, gz, size).and_then(|_| {
            let mut last = 0;
            File::open(sys).and_then(|d| {
                flash::sha_prefix(d, size, |n| {
                    if n - last >= 8 << 20 || n == size {
                        last = n;
                        let _ = std::fs::write(IO_FILE, format!("{size} {n}\n"));
                    }
                })
            })
        });
        match r {
            Ok(got) if &got == want => {
                ok = true;
                break;
            }
            Ok(got) => println!("verify failed (try {attempt}): {got}"),
            Err(e) => println!("write failed (try {attempt}): {e}"),
        }
    }
    println!("phase2: done ok={}, rebooting", ok as u8);
    reboot(&rlog)
}

fn write_image(sys: &str, gz: &str, size: u64) -> std::io::Result<()> {
    let mut dev = OpenOptions::new().write(true).open(sys)?;
    let src = std::io::BufReader::with_capacity(1 << 20, File::open(gz)?);
    let mut last = 0;
    let (_, n) = flash::unpack(src, Some(&mut dev), |_, n| {
        if n - last >= 8 << 20 {
            last = n;
            let _ = std::fs::write(IO_FILE, format!("{n} 0\n"));
        }
    })?;
    dev.sync_all()?;
    let _ = std::fs::write(IO_FILE, format!("{n} 0\n"));
    if n != size {
        return Err(std::io::Error::other(format!("{n} bytes unpacked, {size} expected")));
    }
    Ok(())
}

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
