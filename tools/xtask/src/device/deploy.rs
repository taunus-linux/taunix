//! `cargo xtask deploy`: install the built image on the running device and wait for it to come
//! back.
use super::{last_build, need_root, push, root, root_output, root_shell, same_device, status, tdt};
use crate::config::Config;
use crate::run::{self, say, Result};
use std::path::Path;
use std::time::{Duration, Instant};

/// Also true while the device is locked (release builds refuse everything else then).
fn reachable() -> bool {
    run::quiet(tdt().arg("devices"))
}

fn dots() {
    eprint!(".");
    std::thread::sleep(Duration::from_secs(3));
}

/// `tdt shell` succeeded; says once when the device is locked.
fn unlocked(line: &str, told: &mut bool) -> bool {
    if run::quiet(tdt().args(["shell", line])) {
        return true;
    }
    let locked = tdt()
        .arg("devices")
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("locked: unlock"));
    if !*told && locked {
        eprintln!("\nunlock the device to continue");
        *told = true;
    }
    false
}

/// Push the update to the device and start its installer.
fn install(c: &Config, gz: &Path, sum: &str, boot: bool, wipe: bool) -> Result<()> {
    root_shell("mountpoint -q /data").map_err(|_| "/data not mounted on the device")?;
    root_shell("mkdir -p /data/update && rm -f /data/update/*")?;
    push(&[gz], "/data/update/system.img.gz")?;
    // the installer comes with the update (static), with the boot screen and the device profile it
    // shows progress with
    let (flash, splash) =
        (c.stage("usr/local/sbin/taunus-flash"), c.stage("usr/local/sbin/taunus-splash"));
    push(&[&flash, &splash, &c.devdir.join("device.toml")], "/data/update/")?;
    root_shell("chmod 755 /data/update/taunus-flash /data/update/taunus-splash")?;
    root_shell(&format!("echo {sum} > /data/update/system.sha256"))?;
    if wipe {
        // taunus-flash erases userdata after the system is written
        root_shell("touch /data/update/wipe-data")?;
    }
    if boot {
        push(&[&c.out.join("boot.img"), &c.out.join("boot.sha256")], "/data/update/")?;
    }
    // the device says what is going on (a popup until the restart); older shells do not know the
    // command
    run::quiet(tdt().args([
        "shell",
        &format!(
            "w={}; taunus-shell --update $w || taunix-shell --update $w",
            if wipe { "wipe" } else { "" }
        ),
    ]));
    say("installing on the device (it verifies, writes, reboots; log: /var/log/taunus-flash.log)");
    root_shell("setsid /data/update/taunus-flash /data/update </dev/null >/dev/null 2>&1 &")?;
    Ok(())
}

/// Until the device goes down to reboot, or the installer gives up.
fn wait_for_shutdown() -> Result<()> {
    eprint!("waiting for reboot");
    let start = Instant::now();
    while reachable() {
        dots();
        // taunus-flash gone with the device still up: it stopped before writing (its last line says
        // why)
        if !run::quiet(root().args(["shell", "pgrep -x taunus-flash"])) && reachable() {
            let last = root_output("tail -1 /var/log/taunus-flash.log").unwrap_or_default();
            if last.starts_with("ABORT") {
                eprintln!();
                // the update popup has no buttons: a new shell (its restart loop) takes it away
                run::quiet(tdt().args(["shell", "pkill -x taunus-shell"]));
                return Err(format!("taunus-flash stopped, nothing was written: {last}"));
            }
        }
        if start.elapsed() > Duration::from_secs(300) {
            eprintln!();
            let _ = root_shell("tail -20 /var/log/taunus-flash.log");
            return Err("The device did not reboot".into());
        }
    }
    Ok(())
}

/// Until the rebooted device answers and first-boot setup is through.
fn finish_first_boot() -> Result<()> {
    eprint!("waiting for the device");
    while !reachable() {
        dots();
    }
    eprintln!();
    say("first-boot setup (packages, owners, users; takes a few minutes)");
    let mut told = false;
    while !unlocked("[ ! -e /etc/.firstboot ]", &mut told) {
        dots();
    }
    eprintln!();
    run::run(tdt().args([
        "shell",
        "tail -5 /var/log/taunus-flash.log; grep -E \"failed\" /var/log/firstboot.log | head; true",
    ]))?;
    Ok(())
}

/// The installer's own verdict on the written system partition.
fn check_verified() -> Result<()> {
    let verdict = run::output(tdt().args([
        "shell",
        "awk '/^=== /{v=\"\"} /phase2: done/{v=$0} END{print v}' /var/log/taunus-flash.log",
    ]))?;
    if !verdict.contains("ok=1") {
        return Err(format!(
            "the system partition did not verify (/var/log/taunus-flash.log): {}",
            verdict.trim()
        ));
    }
    Ok(())
}

pub fn deploy(c: &Config, boot: bool, wipe: bool) -> Result<()> {
    let (gz, sum) = (c.rootfs("img.gz"), c.rootfs("sha256"));
    if !gz.is_file() || !sum.is_file() {
        return Err(format!("no built {} image (run cargo xtask rootfs)", c.build_type()));
    }
    if boot && !c.out.join("boot.img").is_file() {
        return Err("no out/boot.img (run cargo xtask kernel)".into());
    }
    let sum = std::fs::read_to_string(&sum)
        .map_err(|e| format!("{}: {e}", sum.display()))?
        .trim()
        .to_string();
    need_root()?;
    same_device(c)?;
    say(&format!(
        "deploy build {} to the device{}",
        last_build(c),
        if boot { " (+ boot image)" } else { "" }
    ));
    install(c, &gz, &sum, boot, wipe)?;
    wait_for_shutdown()?;
    eprintln!(" down");
    if wipe {
        eprintln!(
            "The device restarts into first-boot setup with a fresh user partition. It is not \
             reachable through tdt until developer"
        );
        eprintln!(
            "mode is on again (Settings > About > tap the device name 5 times) and this computer \
             is allowed on the device."
        );
        return Ok(());
    }
    finish_first_boot()?;
    status(c)?;
    check_verified()?;
    eprintln!(
        "rooted debugging is off again{}",
        if c.debug {
            " until you press Keep on the device"
        } else {
            ": turn it on in Settings > Developer (this computer, the passcode)"
        }
    );
    Ok(())
}
