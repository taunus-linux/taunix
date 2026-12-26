//! The running device, through tdt only. Root things (installing files and packages, flashing) need rooted debugging.
use crate::config::Config;
use crate::run::{self, say, Result};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn tdt() -> Command {
    Command::new("tdt")
}

pub fn root() -> Command {
    let mut c = Command::new("tdt");
    c.arg("--root");
    c
}

/// `tdt --root shell <line>`
pub fn root_shell(line: &str) -> Result<()> {
    run::run(root().args(["shell", line]))
}

pub fn root_output(line: &str) -> Result<String> {
    run::output(root().args(["shell", line]))
}

/// A whole script on standard input (`tdt shell` takes only one line as a command).
pub fn root_script(script: &str) -> Result<()> {
    let mut child = root()
        .args(["shell", "sh"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("tdt: {e}"))?;
    let sent = child.stdin.take().map(|mut i| i.write_all(script.as_bytes()));
    let st = child.wait().map_err(|e| format!("tdt: {e}"))?;
    if let Some(Err(e)) = sent {
        return Err(format!("script to the device: {e}"));
    }
    st.success().then_some(()).ok_or_else(|| format!("script on the device failed ({st})"))
}

pub fn push(files: &[&Path], to: &str) -> Result<()> {
    run::run(root().arg("push").args(files).arg(to))
}

/// Also true while the device is locked (release builds refuse everything else then).
fn reachable() -> bool {
    run::quiet(tdt().arg("devices"))
}

pub fn need_root() -> Result<()> {
    if !run::found("tdt") {
        return Err("tdt not found (cargo xtask tdt)".into());
    }
    let devices = tdt().arg("devices").output().map_err(|e| format!("tdt: {e}"))?;
    if !devices.status.success() {
        // what tdt says is the reason (not plugged in, computer not allowed, changed device key, ...)
        let why = [devices.stdout, devices.stderr].concat();
        return Err(format!(
            "Device not reachable through tdt:\n{}",
            String::from_utf8_lossy(&why).trim()
        ));
    }
    if !run::quiet(root().args(["shell", "true"])) {
        return Err("rooted debugging is off: turn on Settings > Developer > Rooted debugging on the device (release builds: choose this computer, its key is `tdt key`, and enter the passcode; debug builds: press Keep after a restart)".into());
    }
    Ok(())
}

/// The `id` line of a device profile.
fn profile_id(toml: &str) -> Option<String> {
    let v = toml
        .lines()
        .find_map(|l| l.trim_start().strip_prefix("id")?.trim_start().strip_prefix('='))?
        .trim();
    Some(v.trim_matches('"').to_string()).filter(|v| !v.is_empty())
}

/// The connected device is the one this build is for: another device's image and profile find the wrong partitions.
pub fn same_device(c: &Config) -> Result<()> {
    let running =
        run::output(tdt().args(["shell", "cat /usr/share/taunus/device.toml 2>/dev/null; true"]))?;
    let want =
        std::fs::read_to_string(c.devdir.join("device.toml")).ok().and_then(|t| profile_id(&t));
    match (profile_id(&running), want) {
        (Some(r), Some(w)) if r != w => Err(format!(
            "the device is '{r}', this build is for '{w}' (DEVICE in {}): set DEVICE={r} there (or point TAUNUS_BUILD_CONF at \
             another conf) and build its image",
            c.conf_file.display()
        )),
        // an image without a profile (or a profile without an id): nothing to compare
        _ => Ok(()),
    }
}

fn last_build(c: &Config) -> String {
    std::fs::read_to_string(c.rootfs("build"))
        .map_or_else(|_| "none".into(), |s| s.trim().to_string())
}

pub fn status(c: &Config) -> Result<()> {
    let running = run::output(tdt().args(["shell", "cat /etc/taunus-build 2>/dev/null || cat /etc/taunix-build 2>/dev/null || echo \"(unknown, image without a build id)\""]))?;
    println!("The device runs build: {running}");
    println!("last local {} build: {}", c.build_type(), last_build(c));
    Ok(())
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
    root_shell("mountpoint -q /data").map_err(|_| "/data not mounted on the device")?;
    root_shell("mkdir -p /data/update && rm -f /data/update/*")?;
    push(&[&gz], "/data/update/system.img.gz")?;
    // the installer comes with the update (static), with the boot screen and the device profile it shows progress with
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
    // the device says what is going on (a popup until the restart); older shells do not know the command
    run::quiet(tdt().args([
        "shell",
        &format!(
            "w={}; taunus-shell --update $w || taunix-shell --update $w",
            if wipe { "wipe" } else { "" }
        ),
    ]));
    say("installing on the device (it verifies, writes, reboots; log: /var/log/taunus-flash.log)");
    root_shell("setsid /data/update/taunus-flash /data/update </dev/null >/dev/null 2>&1 &")?;
    eprint!("waiting for reboot");
    let start = Instant::now();
    while reachable() {
        dots();
        // taunus-flash gone with the device still up: it stopped before writing (its last line says why)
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
    eprintln!(" down");
    if wipe {
        eprintln!("The device restarts into first-boot setup with a fresh user partition. It is not reachable through tdt until developer");
        eprintln!("mode is on again (Settings > About > tap the device name 5 times) and this computer is allowed on the device.");
        return Ok(());
    }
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
    status(c)?;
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

#[cfg(test)]
mod tests {
    use super::profile_id;

    #[test]
    fn profile_ids() {
        assert_eq!(
            profile_id("# x\nid = \"athena\"\nname = \"Echo\"\n").as_deref(),
            Some("athena")
        );
        assert_eq!(profile_id("name = \"x\"\n[usb]\nidle = 1\n"), None);
        assert_eq!(profile_id(""), None);
    }
}
