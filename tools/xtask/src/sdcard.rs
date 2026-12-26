//! The SD card image of a Raspberry Pi: a DOS partition table, the FAT boot partition the firmware
//! reads (kernel, device trees, GPU firmware, config.txt, cmdline.txt), the root filesystem and an
//! empty user partition. Built without root: debugfs reads the files out of the root image, the FAT
//! volume is written by a library.
mod boot;
mod disk;

use crate::config::{value, Config};
use crate::image;
use crate::run::{self, say, Result};
use crate::stamp::{Hash, Stamps};
use boot::boot_file;
use disk::{copy_sparse, mbr, partuuid, sectors, Part};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const MIB: u64 = 1 << 20;
const SECTOR: u64 = 512;
/// the first partition starts 1 MiB in (aligned for SD cards)
const FIRST: u64 = MIB;
/// size of the boot partition: kernel, firmware, device trees
const BOOT_SIZE: u64 = 256 * MIB;
/// size of the user partition (/data); TODO: grow it to the card at the first start
const DATA_SIZE: u64 = 2048 * MIB;

fn fail<E: std::fmt::Display>(what: &str) -> impl Fn(E) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// out/sdcard-<device>[-debug].<ext>
fn out(c: &Config, ext: &str) -> PathBuf {
    c.out.join(format!("sdcard-{}{}.{ext}", c.device, if c.debug { "-debug" } else { "" }))
}

/// The partition table and the three partitions in `img`; its size in bytes.
fn assemble(
    c: &Config,
    signature: u32,
    data_label: &str,
    boot: &Path,
    root_img: &Path,
    img: &Path,
) -> Result<u64> {
    let data = c.base.join("sdcard-data.ext4");
    let _ = std::fs::remove_file(&data);
    run::run(
        Command::new("mkfs.ext4")
            .args(["-q", "-F", "-L", data_label, "-E", "root_owner=0:0"])
            .arg(&data)
            .arg(format!("{}M", DATA_SIZE / MIB)),
    )?;
    let root_size =
        std::fs::metadata(root_img).map_err(fail("root image"))?.len().div_ceil(MIB) * MIB;
    let (p1, p2, p3) = (FIRST, FIRST + BOOT_SIZE, FIRST + BOOT_SIZE + root_size);
    let total = p3 + DATA_SIZE;
    let table = mbr(
        signature,
        &[
            Part { kind: 0x0c, start: sectors(p1)?, sectors: sectors(BOOT_SIZE)? },
            Part { kind: 0x83, start: sectors(p2)?, sectors: sectors(root_size)? },
            Part { kind: 0x83, start: sectors(p3)?, sectors: sectors(DATA_SIZE)? },
        ],
    );
    let _ = std::fs::remove_file(img);
    let mut disk = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(img)
        .map_err(fail(&img.display().to_string()))?;
    disk.set_len(total).map_err(fail("size"))?;
    disk.write_all(&table).map_err(fail("mbr"))?;
    copy_sparse(boot, &mut disk, p1)?;
    copy_sparse(root_img, &mut disk, p2)?;
    copy_sparse(&data, &mut disk, p3)?;
    disk.sync_all().map_err(fail("sync"))?;
    drop(disk);
    let _ = std::fs::remove_file(&data);
    Ok(total)
}

fn compress(img: &Path, gz: &Path, sum: &Path) -> Result<()> {
    say("compress");
    let gzip = if run::found("pigz") { "pigz" } else { "gzip" };
    let mut z = Command::new(gzip);
    if gzip == "pigz" {
        z.args(["-p", &run::cores().to_string()]);
    }
    run::run(z.args(["-1", "-k", "-f"]).arg(img))?;
    std::fs::write(sum, format!("{}\n", run::sha256_file(gz)?)).map_err(fail("sha256"))?;
    Ok(())
}

pub fn build(c: &Config, force: bool, no_test: bool) -> Result<()> {
    if boot_file(c, "config.txt").is_none() {
        return Err(format!("{} has no boot/config.txt: it is not an SD card device", c.device));
    }
    image::rootfs(c, force, no_test)?;
    let root_img = c.rootfs("img");
    let step = format!("sdcard-{}-{}", c.device, c.build_type());
    let stamps = Stamps::new(&c.base);
    let mut h = Hash::default();
    h.text(&run::sha256_file(&root_img)?);
    for d in c.device_dirs() {
        h.path(&d.join("boot"))?;
    }
    let hash = h.finish();
    let (img, gz) = (out(c, "img"), out(c, "img.gz"));
    if !force && img.is_file() && gz.is_file() && stamps.same(&step, &hash) {
        say(&format!("sd card image up to date: {}", img.display()));
        return Ok(());
    }
    stamps.forget(&step);
    say(&format!("sd card image for {} ({} build)", c.device, c.build_type()));
    let text =
        std::fs::read_to_string(c.devdir.join("device.toml")).map_err(fail("device.toml"))?;
    let data_label = value(&text, "data_label");
    if data_label.is_empty() {
        return Err("device.toml has no storage.data_label".into());
    }
    // the disk signature (so the kernel command line can name the root partition): from the root
    // image's hash
    let signature = u32::from_str_radix(&hash[..8], 16).map_err(fail("signature"))? | 1;
    let boot = c.base.join("sdcard-boot.fat");
    boot::volume(c, &root_img, signature, &boot)?;
    let total = assemble(c, signature, &data_label, &boot, &root_img, &img)?;
    let _ = std::fs::remove_file(&boot);
    compress(&img, &gz, &out(c, "sha256"))?;
    stamps.save(&step, &hash)?;
    say(&format!(
        "done: {} ({} MiB, PARTUUID {})",
        img.display(),
        total / MIB,
        partuuid(signature, 2)
    ));
    Ok(())
}
