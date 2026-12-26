//! Sanity-check a built image without booting it (debugfs reads the ext4 file).
mod debugfs;
mod lists;
mod tree;

use crate::config::Config;
use crate::programs::is_static;
use crate::run::{say, Result};
use debugfs::{executable, Image};
use lists::{DEBUG_ONLY, EXECUTABLE, GONE, PRESENT, SETUID, TYPED};
use std::path::Path;

fn contains(data: &[u8], what: &str) -> bool {
    data.windows(what.len()).any(|w| w == what.as_bytes())
}

/// Files that must be there (and runnable), or must not.
fn check_files(img: &Image, bad: &mut Vec<String>) {
    for f in PRESENT.split_whitespace().filter(|f| !img.has(f)) {
        bad.push(format!("MISSING {f}"));
    }
    for f in EXECUTABLE.split_whitespace().filter(|f| !executable(&img.ask(&format!("stat {f}")))) {
        bad.push(format!("NOT EXECUTABLE {f}"));
    }
}

/// The device: its profile and every file of its overlay.
fn check_device(c: &Config, img: &Image, bad: &mut Vec<String>) {
    let id = format!("id = \"{}\"", c.device);
    if !img.ask("cat /usr/share/taunus/device.toml").lines().any(|l| l == id) {
        bad.push(format!("/usr/share/taunus/device.toml is not the profile of {}", c.device));
    }
    let mut own = Vec::new();
    for d in c.device_dirs() {
        let overlay = d.join("overlay");
        tree::files(&overlay, &overlay, &mut own);
    }
    for f in own.iter().filter(|f| !img.has(&format!("/{f}"))) {
        bad.push(format!("MISSING /{f} ({} overlay)", c.device));
    }
}

/// The updater, the old files and the packages.
fn check_system(img: &Image, tmp: &Path, bad: &mut Vec<String>) {
    // the second phase of an update runs while / is overwritten: nothing may come from there
    if img.dump("/usr/local/sbin/taunus-flash", tmp).is_empty() || !is_static(tmp).unwrap_or(false)
    {
        bad.push("taunus-flash is not static".into());
    }
    for f in GONE.split_whitespace().filter(|f| img.has(f)) {
        bad.push(format!("{f} must be gone"));
    }
    if let Some(e) = crate::ldac::check(&img.ask("cat /lib/apk/db/installed")) {
        bad.push(e);
    }
    if !img.ask("ls /var/cache/apk").contains(".apk") {
        bad.push("package cache empty (first-boot apk fix needs it)".into());
    }
}

/// Debug ways in are in debug builds and only there.
fn check_build_type(c: &Config, img: &Image, tmp: &Path, bad: &mut Vec<String>) {
    let kind = c.build_type();
    for f in DEBUG_ONLY.split_whitespace() {
        match (c.debug, img.has(f)) {
            (true, false) => bad.push(format!("MISSING {f} (debug build)")),
            (false, true) => bad.push(format!("{f} must not be in a release build")),
            _ => {}
        }
    }
    if !c.debug && img.has("/etc/ssh/sshd_config.d") {
        bad.push("/etc/ssh/sshd_config.d must not be in a release build".into());
    }
    let console = img
        .ask("cat /etc/inittab")
        .lines()
        .any(|l| l.starts_with("ttyGS0:") && l.contains("--autologin root"));
    if console != c.debug {
        bad.push(format!(
            "{} root login on ttyGS0 in a {kind} build",
            if console { "a" } else { "no" }
        ));
    }
    let other = if c.debug { "release" } else { "debug" };
    for f in TYPED.split_whitespace() {
        let data = img.dump(f, tmp);
        if !contains(&data, &format!("taunus-build-type={kind}"))
            || contains(&data, &format!("taunus-build-type={other}"))
        {
            bad.push(format!("{f} is not a {kind} build"));
        }
    }
}

/// Settings that keep the session and the link closed.
fn check_configs(img: &Image, bad: &mut Vec<String>) {
    // system keys reach the shell; labwc's defaults (Alt-F4, amixer volume, …) stay out
    let rc = img.ask("cat /etc/xdg/labwc/rc.xml");
    if rc.contains("<default") {
        bad.push("/etc/xdg/labwc/rc.xml keeps labwc's default keybinds".into());
    }
    if !rc.contains("taunus-shell --key home") {
        bad.push("/etc/xdg/labwc/rc.xml does not bind the Home key".into());
    }
    // taunus-linkd: its own user, and a data directory nobody else reads
    let link = img.ask("cat /etc/init.d/taunus-linkd");
    for line in [
        "command_user=taunus-link:taunus-link",
        "checkpath -d -o taunus-link:taunus-link -m 0700 /data/link",
    ] {
        if !link.contains(line) {
            bad.push(format!("/etc/init.d/taunus-linkd: no `{line}`"));
        }
    }
}

/// Release builds: no setuid file beyond the list, in the tree the image was made from.
fn check_setuid(c: &Config, bad: &mut Vec<String>) {
    if c.debug {
        return;
    }
    let root = c.base.join("rootfs-build/root");
    let mut found = Vec::new();
    tree::setuid(&root, &root, &mut found);
    for f in found.iter().filter(|f| !SETUID.split_whitespace().any(|s| s == f.as_str())) {
        bad.push(format!("setuid/setgid and not on the list: {f}"));
    }
}

pub fn image(c: &Config) -> Result<()> {
    let path = c.rootfs("img");
    if !path.is_file() {
        return Err(format!("no {} (run cargo xtask rootfs)", path.display()));
    }
    say(&format!("check {}", path.display()));
    let img = Image(path);
    let tmp = c.base.join("xtask-check.tmp");
    let mut bad: Vec<String> = Vec::new();
    check_files(&img, &mut bad);
    check_device(c, &img, &mut bad);
    check_system(&img, &tmp, &mut bad);
    check_build_type(c, &img, &tmp, &mut bad);
    check_configs(&img, &mut bad);
    check_setuid(c, &mut bad);
    if img.ask("cat /etc/taunus-build").trim().ends_with("-debug") != c.debug {
        bad.push(format!("/etc/taunus-build is not a {} build id", c.build_type()));
    }
    let _ = std::fs::remove_file(&tmp);
    for b in &bad {
        eprintln!("  {b}");
    }
    if !bad.is_empty() {
        return Err("image check failed".into());
    }
    eprintln!("  ok");
    Ok(())
}
