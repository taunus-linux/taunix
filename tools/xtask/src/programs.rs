//! The Rust programs: build (cargo rebuilds what changed) and put into the stage directory (only what differs).
use crate::config::Config;
use crate::run::{self, say, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

pub const TARGET: &str = "aarch64-unknown-linux-musl";

/// (crate, program, directory in the image, mode)
const PROGRAMS: &[(&str, &str, &str, u32)] = &[
    ("taunus-shell", "taunus-shell", "bin", 0o755),
    ("taunus-settings", "taunus-settings", "bin", 0o755),
    ("taunus-chat", "taunus-chat", "bin", 0o755),
    ("taunus-voice", "taunus-voice", "bin", 0o755),
    ("taunus-alarm", "taunus-alarm", "bin", 0o755),
    ("taunus-files", "taunus-files", "bin", 0o755),
    ("taunus-files", "taunus-filechooser", "bin", 0o755),
    ("taunus-clockd", "taunus-clockd", "bin", 0o755),
    ("taunus-accounts", "taunus-accountsd", "bin", 0o755),
    ("taunus-calendar", "taunus-calendar", "bin", 0o755),
    ("taunus-cast", "taunus-castd", "bin", 0o755),
    ("taunus-services", "taunus-servicesd", "bin", 0o755),
    ("taunus-skills", "taunus-skillsd", "bin", 0o755),
    ("taunus-browser", "taunus-browser", "bin", 0o755),
    // 0711: readable by no user program, so the kernel keeps it non-dumpable (taunus-keyd gives it the login key)
    ("taunus-browser", "taunus-webview", "bin", 0o711),
    ("taunus-keyd", "taunus-keyd", "sbin", 0o755),
    ("taunus-keyd", "taunus-authd", "sbin", 0o755),
    // the passcode window authd starts (its own user, input from the grabbed touchscreen and remote)
    ("taunus-pinpad", "taunus-pinpad", "sbin", 0o755),
    // the companion app: the link (its own user) and the device side of the API (session)
    ("taunus-link", "taunus-linkd", "sbin", 0o755),
    ("taunus-companion", "taunus-companiond", "bin", 0o755),
    ("taunus-splash", "taunus-splash", "sbin", 0o755),
    ("taunus-fb", "taunus-fb-bridge", "sbin", 0o755),
    // system services (system/services), root: hardware keys and power, USB gadget, /data, first boot, resolvconf for iwd
    ("taunus-system", "taunus-hwd", "sbin", 0o755),
    ("taunus-system", "taunus-updated", "sbin", 0o755),
    ("taunus-system", "taunus-usb", "sbin", 0o755),
    ("taunus-system", "taunus-datamount", "sbin", 0o755),
    ("taunus-system", "taunus-firstboot", "sbin", 0o755),
    ("taunus-system", "resolvconf", "sbin", 0o755),
    // poweroff, reboot: root runs /sbin/*, the session user asks taunus-hwd
    ("taunus-system", "poweroff", "bin", 0o755),
    ("taunus-system", "reboot", "bin", 0o755),
];

/// Apps of debug builds only: (crate = program), their .desktop file and icon in <dir>/data.
const DEBUG_APPS: &[(&str, &str)] = &[("taunus-gallery", "apps/gallery")];

const WAKE_URL: &str = "https://github.com/dscripka/openWakeWord/releases/download/v0.5.1";

/// Copy when content or mode differ. Written beside the target and renamed over it.
pub fn install(from: &Path, to: &Path, mode: u32) -> Result<bool> {
    let fail = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let new = std::fs::read(from).map_err(|e| fail(from, e))?;
    let same = std::fs::symlink_metadata(to)
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o7777 == mode)
        && std::fs::read(to).is_ok_and(|old| old == new);
    if same {
        return Ok(false);
    }
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| fail(d, e))?;
    }
    let tmp =
        to.with_file_name(format!(".{}.new", to.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(&tmp, new)
        .and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode)))
        .and_then(|_| std::fs::rename(&tmp, to))
        .map_err(|e| fail(to, e))?;
    Ok(true)
}

fn link(target: &Path, at: &Path) -> Result<()> {
    if std::fs::read_link(at).is_ok_and(|t| t == target) {
        return Ok(());
    }
    let _ = std::fs::remove_file(at);
    std::os::unix::fs::symlink(target, at).map_err(|e| format!("{}: {e}", at.display()))
}

/// The aarch64 sysroot every device program links against (image/build-sysroot.sh), built when it is missing.
pub fn sysroot(c: &Config) -> Result<()> {
    // the newest package it needs: older sysroots are built again
    if c.base.join("sysroot-aarch64/usr/include/espeak-ng/speak_lib.h").is_file() {
        return Ok(());
    }
    say("sysroot (aarch64 musl, for linking; image/build-sysroot.sh)");
    run::run(&mut Command::new(c.root.join("image/build-sysroot.sh")))
}

/// tdt (PC, with the `control` window) and tdtd (device: no GUI crates).
pub fn tdt(c: &Config) -> Result<()> {
    sysroot(c)?;
    let dir = c.root.join("tools/tdt");
    let target = c.base.join("cargo-target/tdt");
    say(&format!("tdt (PC) + tdtd (device, aarch64 musl, {} build)", c.build_type()));
    let jobs = run::jobs();
    let cargo = || {
        let mut x = run::cargo(&dir);
        x.env("CARGO_TARGET_DIR", &target).args(["build", "--release", &jobs]);
        x
    };
    run::run(&mut cargo())?;
    let features: &[&str] = if c.debug { &["--features", "debug-build"] } else { &[] };
    // the root's .cargo/config.toml (dynamic linking) applies here too: tdtd is static, no flags
    run::run(
        cargo()
            .env("RUSTFLAGS", "")
            .arg("--no-default-features")
            .args(features)
            .args(["--target", TARGET, "--bin", "tdtd"]),
    )?;
    if install(&target.join(TARGET).join("release/tdtd"), &c.stage("usr/local/bin/tdtd"), 0o755)? {
        eprintln!("  new: tdtd");
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let local = Path::new(&home).join(".local/bin");
    std::fs::create_dir_all(&local).map_err(|e| format!("{}: {e}", local.display()))?;
    link(&target.join("release/tdt"), &local.join("tdt"))
}

/// The Rust UI workspace (aarch64 linker in .cargo/config.toml, sysroot: image/build-sysroot.sh).
/// `profile`: the cargo profile, "release" for images, "sync" for the live device.
pub fn ui(c: &Config, profile: &str) -> Result<()> {
    sysroot(c)?;
    say(&format!(
        "ui (shell, apps, daemons, system services, device aarch64 musl, {} build)",
        c.build_type()
    ));
    let dir = &c.root;
    let mut crates: Vec<&str> = PROGRAMS.iter().map(|p| p.0).collect();
    crates.dedup();
    if c.debug {
        crates.extend(DEBUG_APPS.iter().map(|a| a.0));
    }
    // libtaunus_ui.so: Slint windows for Ruby and C# apps (runtimes.rs)
    crates.push("taunus-ui");
    let mut cargo = run::cargo(dir);
    cargo.args(["build", "--profile", profile, &run::jobs(), "--target", TARGET]);
    for p in &crates {
        cargo.args(["-p", p]);
    }
    match &c.google {
        Some((id, secret)) => {
            say(&format!("Google sign-in: on (client from {})", c.conf_file.display()));
            cargo.env("TAUNUS_GOOGLE_CLIENT_ID", id).env("TAUNUS_GOOGLE_CLIENT_SECRET", secret);
        }
        None => {
            say(&format!("Google sign-in: off (no GOOGLE_CLIENT_ID in {})", c.conf_file.display()));
            cargo.args(["--features", "taunus-settings/no-google"]);
        }
    }
    if c.debug {
        // compiled in: taunus-authd (rooted debugging), Settings and the lock screen (they say "Debug build")
        cargo.args(["--features", "taunus-core/debug-build"]);
    }
    run::run(&mut cargo)?;

    let built = c.base.join("cargo-target/ui").join(TARGET).join(profile);
    let mut new = Vec::new();
    for (_, program, to, mode) in PROGRAMS {
        if install(&built.join(program), &c.stage(&format!("usr/local/{to}/{program}")), *mode)? {
            new.push(*program);
        }
    }
    for (program, source) in DEBUG_APPS {
        let data = dir.join(source).join("data");
        let files = [
            (built.join(program), c.stage(&format!("usr/local/bin/{program}")), 0o755),
            (
                data.join(format!("{program}.desktop")),
                c.stage(&format!("usr/local/share/applications/{program}.desktop")),
                0o644,
            ),
            (
                data.join(format!("{program}.svg")),
                c.stage(&format!("usr/share/icons/hicolor/scalable/apps/{program}.svg")),
                0o644,
            ),
        ];
        for (from, to, mode) in files {
            if !c.debug {
                let _ = std::fs::remove_file(&to);
            } else if install(&from, &to, mode)? && mode == 0o755 {
                new.push(*program);
            }
        }
    }
    new.extend(crate::runtimes::stage(c, &built)?);
    new.extend(crate::ldrop::build(c)?);
    if crate::skills::stage(c)? {
        new.push("skills");
    }
    if flash_program(c, profile)? {
        new.push("taunus-flash");
    }
    wake_models(c)?;
    if crate::ldac::build(c)? {
        new.push("LDAC plugin");
    }
    // the same program; started under this name it runs Setup
    link(Path::new("taunus-settings"), &c.stage("usr/local/bin/taunus-setup"))?;
    eprintln!("  new: {}", if new.is_empty() { "nothing".into() } else { new.join(" ") });
    Ok(())
}

/// taunus-flash runs its second phase while the root filesystem is overwritten: static (crt-static), so it needs no
/// loader or library from there. Own target dir: other RUSTFLAGS would rebuild the whole workspace.
fn flash_program(c: &Config, profile: &str) -> Result<bool> {
    let sysroot = c.base.join("sysroot-aarch64");
    let target = c.base.join("cargo-target/ui-static");
    let flags = format!(
        "-C target-feature=+crt-static -C link-arg=--target=aarch64-alpine-linux-musl -C link-arg=--sysroot={} -C link-arg=-fuse-ld=lld",
        sysroot.display()
    );
    run::run(run::cargo(&c.root).env("CARGO_TARGET_DIR", &target).env("RUSTFLAGS", flags).args([
        "build",
        "--profile",
        profile,
        &run::jobs(),
        "-p",
        "taunus-system",
        "--bin",
        "taunus-flash",
        "--target",
        TARGET,
    ]))?;
    let f = target.join(TARGET).join(profile).join("taunus-flash");
    if !is_static(&f)? {
        return Err("taunus-flash is not static".into());
    }
    install(&f, &c.stage("usr/local/sbin/taunus-flash"), 0o755)
}

pub fn is_static(program: &Path) -> Result<bool> {
    Ok(!run::output(Command::new("readelf").arg("-l").arg(program))?
        .contains("Requesting program interpreter"))
}

/// openWakeWord v0.5.1 release; the pretrained models are CC BY-NC-SA 4.0
fn wake_models(c: &Config) -> Result<()> {
    let dir = c.stage("usr/share/taunus/voice");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for f in ["melspectrogram.onnx", "embedding_model.onnx", "hey_jarvis_v0.1.onnx"] {
        let to = dir.join(f);
        if std::fs::metadata(&to).is_ok_and(|m| m.len() > 0) {
            continue;
        }
        let part = dir.join(format!(".{f}.part"));
        run::run(
            Command::new("curl").args(["-sfL", "-o"]).arg(&part).arg(format!("{WAKE_URL}/{f}")),
        )?;
        std::fs::rename(&part, &to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_only_differences() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("out/b"));
        std::fs::write(&a, "one").unwrap();
        assert!(install(&a, &b, 0o755).unwrap());
        assert!(!install(&a, &b, 0o755).unwrap());
        assert!(install(&a, &b, 0o711).unwrap());
        std::fs::write(&a, "two").unwrap();
        assert!(install(&a, &b, 0o711).unwrap());
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "two");
    }
}
