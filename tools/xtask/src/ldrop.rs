//! Quick Share: `ldropd` and the `ldrop` command from the git submodule third_party/ldrop
//! (docs/QUICKSHARE.md), a cargo workspace of its own. The commit the repository pins is what gets
//! built.
use crate::config::Config;
use crate::programs::{install, TARGET};
use crate::run::{self, say, Result};
use std::process::Command;

pub const DIR: &str = "third_party/ldrop";
const PROGRAMS: [&str; 2] = ["ldropd", "ldrop"];

/// A clone without --recurse-submodules has an empty directory: fetch it. One that is checked out
/// is left alone (someone may be working in it), a different commit than the pinned one is only
/// reported.
fn checkout(c: &Config) -> Result<()> {
    let git = |args: &[&str]| {
        let mut x = Command::new("git");
        x.current_dir(&c.root).args(args).arg(DIR);
        x
    };
    if !c.root.join(DIR).join("Cargo.toml").is_file() {
        say(&format!("fetch {DIR} (git submodule)"));
        return run::run(&mut git(&["submodule", "update", "--init", "--"]));
    }
    // a source archive without git has nothing to compare with
    if c.root.join(".git").exists()
        && run::output(&mut git(&["submodule", "status", "--"]))?.starts_with('+')
    {
        say(&format!("note: {DIR} is not at the pinned commit (git submodule update {DIR})"));
    }
    Ok(())
}

/// Build and stage. The names of the programs that changed.
pub fn build(c: &Config) -> Result<Vec<&'static str>> {
    checkout(c)?;
    if !run::found("protoc") {
        return Err(
            "protoc is missing (package protobuf or protobuf-compiler): third_party/ldrop needs it"
                .into(),
        );
    }
    say("Quick Share (third_party/ldrop)");
    let target = c.base.join("cargo-target/ldrop");
    let mut cargo = run::cargo(&c.root.join(DIR));
    cargo
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_PROFILE_RELEASE_LTO", "thin")
        .env("CARGO_PROFILE_RELEASE_STRIP", "true")
        .args([
            "build",
            "--release",
            "--locked",
            &run::jobs(),
            "--target",
            TARGET,
            "-p",
            "ldropd",
            "-p",
            "ldrop-cli",
        ]);
    run::run(&mut cargo)?;
    let mut new = Vec::new();
    for p in PROGRAMS {
        if install(
            &target.join(TARGET).join("release").join(p),
            &c.stage(&format!("usr/local/bin/{p}")),
            0o755,
        )? {
            new.push(p);
        }
    }
    Ok(new)
}
