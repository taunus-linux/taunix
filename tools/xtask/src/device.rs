//! The running device, through tdt only. Root things (installing files and packages, flashing) need
//! rooted debugging.
mod deploy;

use crate::config::Config;
use crate::run::{self, Result};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub use deploy::deploy;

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

pub fn need_root() -> Result<()> {
    if !run::found("tdt") {
        return Err("tdt not found (cargo xtask tdt)".into());
    }
    let devices = tdt().arg("devices").output().map_err(|e| format!("tdt: {e}"))?;
    if !devices.status.success() {
        // what tdt says is the reason (not plugged in, computer not allowed, changed device key,
        // ...)
        let why = [devices.stdout, devices.stderr].concat();
        return Err(format!(
            "Device not reachable through tdt:\n{}",
            String::from_utf8_lossy(&why).trim()
        ));
    }
    if !run::quiet(root().args(["shell", "true"])) {
        return Err("rooted debugging is off: turn on Settings > Developer > Rooted \
                    debugging on the device (release builds: choose this computer, its key is \
                    `tdt key`, and enter the passcode; debug builds: press Keep after a restart)"
            .into());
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

/// The connected device is the one this build is for: another device's image and profile find the
/// wrong partitions.
pub fn same_device(c: &Config) -> Result<()> {
    let running =
        run::output(tdt().args(["shell", "cat /usr/share/taunus/device.toml 2>/dev/null; true"]))?;
    let want =
        std::fs::read_to_string(c.devdir.join("device.toml")).ok().and_then(|t| profile_id(&t));
    match (profile_id(&running), want) {
        (Some(r), Some(w)) if r != w => Err(format!(
            "the device is '{r}', this build is for '{w}' (DEVICE in {}): set DEVICE={r} \
             there (or point TAUNUS_BUILD_CONF at another conf) and build its image",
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
    let running = run::output(tdt().args([
        "shell",
        "cat /etc/taunus-build 2>/dev/null || cat /etc/taunix-build 2>/dev/null || \
         echo \"(unknown, image without a build id)\"",
    ]))?;
    println!("The device runs build: {running}");
    println!("last local {} build: {}", c.build_type(), last_build(c));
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
