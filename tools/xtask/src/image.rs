//! The images: the root filesystem (build-rootfs.sh, then checked and compressed) and the kernel's
//! boot image.
use crate::config::Config;
use crate::run::{self, say, Result};
use crate::stamp::{Hash, Stamps};
use crate::{check, programs, tests_run};
use std::path::{Path, PathBuf};
use std::process::Command;

fn techo5(c: &Config) -> PathBuf {
    c.base.join("techo5")
}

/// Whether the device has a kernel build of its own (athena); the Raspberry Pi's kernel is an
/// Alpine package.
pub fn has_kernel(c: &Config) -> bool {
    c.devdir.join("kernel/build-kernel.sh").is_file()
}

pub fn kernel(c: &Config) -> Result<()> {
    if !has_kernel(c) {
        return Err(format!(
            "{} has no kernel build (devices/{}/kernel): its kernel comes with the image",
            c.device, c.device
        ));
    }
    let t5 = techo5(c);
    if !t5.is_dir() {
        return Err(format!("TECHO5 checkout missing: {}", t5.display()));
    }
    say("kernel (all cores)");
    let kbuild = c.base.join("kbuild");
    run::run(Command::new(c.devdir.join("kernel/build-kernel.sh")).arg(&t5).arg(&kbuild))?;
    say("boot image: fill speaker tuning from the stock boot image");
    let stock = std::env::var_os("STOCK_BOOT")
        .map_or_else(|| c.base.join("backup/boot.img"), PathBuf::from);
    let boot = c.out.join("boot.img");
    run::run(
        Command::new("python3")
            .arg("-I")
            .arg(c.devdir.join("kernel/make-boot.py"))
            .arg(&t5)
            .arg(kbuild.join("out/boot-athena.img"))
            .arg(stock)
            .arg(&boot),
    )?;
    run::run(
        Command::new("python3")
            .arg("-I")
            .arg(t5.join("tools/linux/athena/kernel/check-boot.py"))
            .arg("--filled")
            .arg(&boot),
    )?;
    let sum = run::sha256_file(&boot)?;
    std::fs::write(c.out.join("boot.sha256"), sum + "\n").map_err(|e| format!("boot.sha256: {e}"))
}

pub fn kernel_stale(c: &Config) -> bool {
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let Some(boot) = time(&c.out.join("boot.img")) else { return true };
    ["kernel/kernel.fragment", "kernel/build-kernel.sh"]
        .iter()
        .any(|f| time(&c.devdir.join(f)).is_some_and(|t| t > boot))
}

/// Everything that goes into the image (Alpine's packages are only known by name: --force fetches
/// newer ones).
fn inputs(c: &Config) -> Result<String> {
    let mut h = Hash::default();
    h.text(c.build_type()).text(&c.device);
    for p in ["image/rootfs", "image/packages.txt", "image/build-rootfs.sh", "res/ringtones"] {
        h.path(&c.root.join(p))?;
    }
    h.path(&c.stage(""))?;
    for d in c.device_dirs() {
        h.path(d)?;
    }
    if c.devdir.join("kernel").is_dir() {
        h.path(&c.base.join("kbuild/ramdisk-firmware"))?;
    }
    if c.debug {
        // the SSH key debug images allow (build-rootfs.sh)
        let key = std::env::var_os("PUBKEY").map(PathBuf::from);
        let home = std::env::var_os("HOME").map(|h| Path::new(&h).join(".ssh/id_ed25519.pub"));
        if let Some(k) = key.or(home) {
            h.path(&k)?;
        }
    }
    Ok(h.finish())
}

pub fn rootfs(c: &Config, force: bool, no_test: bool) -> Result<()> {
    if no_test {
        crate::sdk::generate(c, force)?;
    } else {
        tests_run::all(c, force)?;
    }
    programs::tdt(c)?;
    programs::ui(c, "release")?;
    let (img, gz) = (c.rootfs("img"), c.rootfs("img.gz"));
    let step = format!("rootfs-{}-{}", c.device, c.build_type());
    let stamps = Stamps::new(&c.base);
    let hash = inputs(c)?;
    let complete = [&img, &gz, &c.rootfs("sha256"), &c.rootfs("build")].iter().all(|p| p.is_file());
    if !force && complete && stamps.same(&step, &hash) {
        let id = std::fs::read_to_string(c.rootfs("build")).unwrap_or_default();
        say(&format!("image up to date: {} (build {})", img.display(), id.trim()));
        return Ok(());
    }
    // an image that fails half way must not look finished
    stamps.forget(&step);
    for p in [&gz, &c.rootfs("sha256"), &c.rootfs("build")] {
        let _ = std::fs::remove_file(p);
    }
    // <stamp>-<build type>: taunus-updated reads both parts (docs/OTA.md)
    let id =
        format!("{}-{}", run::output(Command::new("date").arg("+%Y%m%d-%H%M%S"))?, c.build_type());
    say(&format!(
        "rootfs {id}, {} build for {} ({} packages from image/packages.txt)",
        c.build_type(),
        c.device,
        c.packages()?.len()
    ));
    run::run(
        Command::new(c.root.join("image/build-rootfs.sh"))
            .arg("-o")
            .arg(&img)
            .env("BUILD_ID", &id)
            .env("BUILD_TYPE", c.build_type())
            .env("DEVICE", &c.device)
            .env("WORK", c.base.join("rootfs-build"))
            .env("STAGE", c.stage("")),
    )?;
    check::image(c)?;
    say("compress for deploy");
    let gzip = if run::found("pigz") { "pigz" } else { "gzip" };
    let mut z = Command::new(gzip);
    if gzip == "pigz" {
        z.args(["-p", &run::cores().to_string()]);
    }
    run::run(z.args(["-1", "-k"]).arg(&img))?;
    let write = |p: PathBuf, s: &str| {
        std::fs::write(&p, format!("{s}\n")).map_err(|e| format!("{}: {e}", p.display()))
    };
    write(c.rootfs("sha256"), &run::sha256_file(&img)?)?;
    write(c.rootfs("build"), &id)?;
    stamps.save(&step, &hash)?;
    let mib = std::fs::metadata(&img).map(|m| m.len() >> 20).unwrap_or(0);
    say(&format!("done: {} ({mib} MiB, build {id})", img.display()));
    Ok(())
}
