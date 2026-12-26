//! The debug tool: `tdt` for this computer, `tdtd` for the device.
use super::{install, link, sysroot, TARGET};
use crate::config::Config;
use crate::run::{self, say, Result};
use std::path::Path;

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
