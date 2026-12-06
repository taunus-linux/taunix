//! image/rootfs, the built programs and packages.txt onto the running device, without a reboot (fast path for programs, config, packages).
use crate::config::Config;
use crate::device::{self, root_output, root_script, root_shell};
use crate::run::{self, say, Result};
use crate::{programs, sdk};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};

/// packages gone from packages.txt (doas, Flatpak, portals, macropad's gcompat, weston of old images)
const GONE: &str = "doas flatpak bazaar xdg-desktop-portal xdg-desktop-portal-gtk gcompat weston weston-backend-drm weston-shell-desktop weston-terminal";
const DEBUG_TOOLS: &str = "libinput-tools evtest wayland-utils fastfetch wlr-randr firefox spotifyd spotifyd-openrc";
/// installed by Alpine itself
const BASE_PACKAGES: &[&str] = &["alpine-baselayout", "alpine-keys", "alpine-release", "apk-tools", "busybox", "musl-utils"];

/// A directory's content into a directory of the device (files only added or replaced).
fn copy(dir: &Path, to: &str, tar_args: &[&str]) -> Result<()> {
    let mut tar = Command::new("tar")
        .args(["--owner=0", "--group=0", "--numeric-owner", "--exclude=__pycache__"])
        .args(tar_args)
        .arg("-C")
        .arg(dir)
        .args(["-c", "."])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("tar: {e}"))?;
    let pipe = tar.stdout.take().ok_or("tar: no output")?;
    let sent = run::run(Command::new("tdt").args(["--root", "shell", &format!("tar -x -o -C {to}")]).stdin(pipe));
    let packed = tar.wait().map_err(|e| format!("tar: {e}"))?;
    sent?;
    packed.success().then_some(()).ok_or_else(|| format!("tar {} failed", dir.display()))
}

/// Installed by hand: in the device's world, not in packages.txt.
pub fn extra(world: &str, wanted: &[String]) -> Vec<String> {
    let names: BTreeSet<&str> = world.split_whitespace().filter_map(|w| w.split(['<', '>', '=', '~']).next()).collect();
    names.into_iter().filter(|n| !BASE_PACKAGES.contains(n) && !wanted.iter().any(|w| w == n)).map(String::from).collect()
}

/// Wanted packages the device's world does not name yet (`!name` entries included): none, no apk run (it would
/// fetch the repositories' indexes over the device's network for nothing).
pub fn missing(world: &str, wanted: &[String]) -> Vec<String> {
    let names: BTreeSet<&str> = world.split_whitespace().filter_map(|w| w.split(['<', '>', '=', '~']).next()).collect();
    wanted.iter().filter(|w| !names.contains(w.as_str())).cloned().collect()
}

pub fn live(c: &Config, force: bool) -> Result<()> {
    sdk::generate(c, force)?;
    programs::tdt(c)?;
    programs::ui(c, "sync")?;
    device::need_root()?;
    device::same_device(c)?;
    // the packages (alpine-base vs busybox-suid), ssh and su differ: change the build type with an image
    let running = root_output("cat /etc/taunus-build 2>/dev/null || true")?;
    // programs and paths were renamed (taunix → taunus): an older image only takes a new image
    if running.is_empty() {
        return Err("the device runs an image from before the rename to Taunus Linux (or without a build id): deploy an image first (cargo xtask rootfs, then cargo xtask deploy)".into());
    }
    if running.ends_with("-debug") != c.debug {
        return Err(format!("the device runs build '{running}', this is a {} build: deploy a {0} image first (cargo xtask rootfs, then cargo xtask deploy)", c.build_type()));
    }
    say(&format!("rootfs files + programs + {} overlay + profile + ringtones -> device (no deletes but ringtones)", c.device));
    copy(&c.root.join("image/rootfs"), "/", &[])?;
    copy(&c.stage(""), "/", &[])?;
    if c.devdir.join("overlay").is_dir() {
        copy(&c.devdir.join("overlay"), "/", &[])?;
    }
    // the device has exactly these ringtones: removed ones go too
    root_shell("rm -rf /usr/share/taunus/ringtones && mkdir -p /usr/share/taunus/ringtones")?;
    copy(&c.root.join("res/ringtones"), "/usr/share/taunus/ringtones", &["--exclude=.gitignore", "--mode=u=rwX,go=rX"])?;
    device::push(&[&c.devdir.join("device.toml")], "/usr/share/taunus/device.toml")?;
    root_script(include_str!("../scripts/sync-cleanup.sh"))?;
    if c.debug {
        root_shell("grep -q '^ttyGS0:' /etc/inittab || echo 'ttyGS0::respawn:/sbin/agetty --autologin root -L 115200 ttyGS0 vt100' >> /etc/inittab")?;
    } else {
        root_script(include_str!("../scripts/sync-release.sh"))?;
    }
    say("packages");
    // before the new set goes in
    let gone = if c.debug { GONE.to_string() } else { format!("{GONE} {DEBUG_TOOLS}") };
    root_shell(&format!("p=$(apk info -e {gone}); [ -z \"$p\" ] || apk del -q $p")).map_err(|_| "apk del failed (see above)")?;
    let wanted = c.packages()?;
    let new = missing(&root_output("cat /etc/apk/world")?, &wanted);
    if new.is_empty() {
        println!("packages: all there");
    } else {
        println!("packages: adding {}", new.join(" "));
        root_shell(&format!("apk add -q {}", wanted.join(" ")))
            .map_err(|_| "apk add failed (see above): the device has a mix of old and new packages")?;
    }
    if !c.debug {
        root_shell("for f in /bin/bbsuid /usr/sbin/sshd /root/.ssh/authorized_keys; do [ ! -e $f ] || { echo \"$f is still there\"; exit 1; }; done")
            .map_err(|_| "debug access is still on the device")?;
    }
    let extra = extra(&root_output("cat /etc/apk/world")?, &wanted);
    if !extra.is_empty() {
        println!("installed on the device but not in packages.txt (lost on the next deploy): {}", extra.join(" "));
    }
    say("reload udev rules + labwc config");
    root_shell("udevadm control --reload; udevadm trigger -s input -c change; pkill -HUP -x labwc || true")?;
    // Programs still running an older binary than the one now installed are stopped: the session's own (shell,
    // daemons) come back by themselves (labwc autostart loops), apps when opened again. Root services need a reboot.
    say("restart changed programs");
    root_script(include_str!("../scripts/restart-changed.sh"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_installed_packages() {
        let wanted = ["labwc".to_string()];
        assert_eq!(extra("busybox\nlabwc>=1\nhtop=3.0\n", &wanted), ["htop"]);
    }

    #[test]
    fn packages_already_there() {
        let wanted = ["labwc".to_string(), "!busybox-suid".to_string(), "foot".to_string()];
        assert!(missing("labwc>=1\n!busybox-suid\nfoot\n", &wanted).is_empty());
        assert_eq!(missing("labwc\nbusybox-suid\n", &wanted), ["!busybox-suid", "foot"]);
    }
}
