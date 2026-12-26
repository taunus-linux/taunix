//! LDAC from phones (Settings › Developer, session/cast/src/ldac.rs). Alpine's PipeWire only has
//! Sony's encoder; this builds the same codec plugin with the decoder too: PipeWire's own source of
//! the version in the image, and libldacdec (unofficial, reverse-engineered) as libldacBT_dec. Both
//! land in usr/lib/taunus/spa-ldac, a plugin directory WirePlumber reads before the system one
//! while the option is on. The codec loader refuses a plugin of another PipeWire version: the image
//! check holds the package to PIPEWIRE.
use crate::config::Config;
use crate::programs::install;
use crate::run::{self, say, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The pipewire-spa-bluez version of the image (the plugin is built from this source).
pub const PIPEWIRE: &str = "1.6.8";
const PIPEWIRE_SHA256: &str = "8181172a1d95131f6af8bbc0b98f90b2a33349b042b84c3ce57dd5d11348cc58";
const LDACDEC: &str = "c90094b15e25aef0e47c6d775fa94aceb36cabbc";
const LDACDEC_SHA256: &str = "9b7378bfb61269530bf990ed35cfd91512f9425bd0182a12424f5210ed79f625";

pub const DIR: &str = "usr/lib/taunus/spa-ldac";
pub const PLUGIN: &str = "bluez5/libspa-codec-bluez5-ldac.so";
const DECODER: &str = "libldacBT_dec.so.1";

/// `url` into `dir` (once), unpacked; its sha256 must be `sha`. The unpacked tree's top directory.
fn source(dir: &Path, url: &str, sha: &str, top: &str) -> Result<PathBuf> {
    let tree = dir.join(top);
    if tree.is_dir() {
        return Ok(tree);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tar = dir.join(format!("{top}.tar.gz"));
    if !tar.is_file() || run::sha256_file(&tar)? != sha {
        let part = dir.join(format!(".{top}.part"));
        run::run(Command::new("curl").args(["-sfL", "-o"]).arg(&part).arg(url))?;
        let got = run::sha256_file(&part)?;
        if got != sha {
            return Err(format!("{url}: sha256 {got}, expected {sha}"));
        }
        std::fs::rename(&part, &tar).map_err(|e| format!("{}: {e}", tar.display()))?;
    }
    run::run(Command::new("tar").arg("-xzf").arg(&tar).arg("-C").arg(dir))?;
    Ok(tree)
}

fn cc(c: &Config) -> Command {
    let mut x = Command::new(c.root.join("image/cross/aarch64-clang"));
    x.args(["-O2", "-fPIC", "-shared", "-std=gnu11", "-fuse-ld=lld", "-w"]);
    x
}

/// The decoder library and PipeWire's plugin with it, into `out`.
fn compile(c: &Config, pw: &Path, dec: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out.join("bluez5")).map_err(|e| format!("{}: {e}", out.display()))?;
    // the decoder: self-contained, double precision
    let mut x = cc(c);
    x.args(["-DDOUBLE64", &format!("-Wl,-soname,{DECODER}"), "-o"]).arg(out.join(DECODER));
    for f in [
        "libldacdec.c",
        "bit_allocation.c",
        "huffCodes.c",
        "bit_reader.c",
        "utility.c",
        "imdct.c",
        "spectrum.c",
    ] {
        x.arg(dec.join(f));
    }
    run::run(x.arg("-lm"))?;
    // PipeWire's plugin as meson builds it, with ENABLE_LDAC_DEC; it finds the decoder one
    // directory up
    let bluez = pw.join("spa/plugins/bluez5");
    let sysroot = c.base.join("sysroot-aarch64");
    run::run(
        cc(c)
            .args([
                "-D_GNU_SOURCE",
                "-fvisibility=hidden",
                "-DCODEC_PLUGIN",
                "-DENABLE_LDAC_ABR",
                "-DENABLE_LDAC_DEC",
            ])
            .arg("-I")
            .arg(pw.join("spa/include"))
            .arg("-I")
            .arg(&bluez)
            .arg("-I")
            .arg(sysroot.join("usr/include/ldac"))
            .arg(bluez.join("a2dp-codec-ldac.c"))
            .arg(bluez.join("media-codecs.c"))
            .arg("-L")
            .arg(out)
            .args([
                &format!("-l:{DECODER}"),
                "-lldacBT_enc",
                "-lldacBT_abr",
                "-Wl,-rpath,$ORIGIN/..",
                "-Wl,--no-undefined",
                "-o",
            ])
            .arg(out.join(PLUGIN)),
    )?;
    Ok(())
}

/// Build (when a source or this recipe changed) and stage. True when the stage changed.
pub fn build(c: &Config) -> Result<bool> {
    let dir = c.base.join("ldac");
    let pw = source(
        &dir,
        &format!(
            "https://gitlab.freedesktop.org/pipewire/pipewire/-/archive/{PIPEWIRE}/\
             pipewire-{PIPEWIRE}.tar.gz"
        ),
        PIPEWIRE_SHA256,
        &format!("pipewire-{PIPEWIRE}"),
    )?;
    let dec = source(
        &dir,
        &format!("https://github.com/anonymix007/libldacdec/archive/{LDACDEC}.tar.gz"),
        LDACDEC_SHA256,
        &format!("libldacdec-{LDACDEC}"),
    )?;
    let out = dir.join("out");
    let stamp = out.join("built");
    let recipe = format!("{PIPEWIRE} {LDACDEC} 1");
    if std::fs::read_to_string(&stamp).ok().as_deref() != Some(recipe.as_str()) {
        say(&format!("LDAC decoder plugin (PipeWire {PIPEWIRE}, libldacdec {})", &LDACDEC[..7]));
        let _ = std::fs::remove_file(&stamp);
        compile(c, &pw, &dec, &out)?;
        std::fs::write(&stamp, &recipe).map_err(|e| format!("{}: {e}", stamp.display()))?;
    }
    let a = install(&out.join(DECODER), &c.stage(&format!("{DIR}/{DECODER}")), 0o755)?;
    let b = install(&out.join(PLUGIN), &c.stage(&format!("{DIR}/{PLUGIN}")), 0o755)?;
    Ok(a | b)
}

/// The image's PipeWire is the one the plugin was built for (`installed`: /lib/apk/db/installed).
pub fn check(installed: &str) -> Option<String> {
    let mut lines = installed.lines().skip_while(|l| *l != "P:pipewire-spa-bluez");
    let version = lines.find_map(|l| l.strip_prefix("V:"));
    match version {
        Some(v) if v.split_once("-r").map_or(v, |(v, _)| v) == PIPEWIRE => None,
        Some(v) => Some(format!(
            "pipewire-spa-bluez is {v}, the LDAC plugin is built for {PIPEWIRE} \
             (tools/xtask/src/ldac.rs)"
        )),
        None => Some("pipewire-spa-bluez is not installed".into()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pipewire_version() {
        let db = format!(
            "P:pipewire\nV:1.0-r0\n\nP:pipewire-spa-bluez\nA:aarch64\nV:{}-r4\n",
            super::PIPEWIRE
        );
        assert_eq!(super::check(&db), None);
        assert!(super::check("P:pipewire-spa-bluez\nV:1.7.0-r0\n").unwrap().contains("1.7.0"));
        assert!(super::check("P:pipewire\nV:1.6.8-r4\n").is_some());
    }
}
