//! The SD card image of a Raspberry Pi: a DOS partition table, the FAT boot partition the firmware reads (kernel,
//! device trees, GPU firmware, config.txt, cmdline.txt), the root filesystem and an empty user partition.
//! Built without root: debugfs reads the files out of the root image, the FAT volume is written by a library.
use crate::config::{value, Config};
use crate::image;
use crate::run::{self, say, Result};
use crate::stamp::{Hash, Stamps};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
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

/// One partition table entry: type byte, start and length in 512 byte sectors.
pub struct Part {
    pub kind: u8,
    pub start: u32,
    pub sectors: u32,
}

/// A master boot record with the given disk signature and up to four partitions (LBA addressing; CHS unused).
pub fn mbr(signature: u32, parts: &[Part]) -> [u8; 512] {
    let mut b = [0u8; 512];
    b[0x1B8..0x1BC].copy_from_slice(&signature.to_le_bytes());
    for (i, p) in parts.iter().enumerate().take(4) {
        let e = 0x1BE + 16 * i;
        b[e + 1..e + 4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
        b[e + 4] = p.kind;
        b[e + 5..e + 8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
        b[e + 8..e + 12].copy_from_slice(&p.start.to_le_bytes());
        b[e + 12..e + 16].copy_from_slice(&p.sectors.to_le_bytes());
    }
    b[510] = 0x55;
    b[511] = 0xAA;
    b
}

/// What the kernel calls the partition: PARTUUID=<signature>-<number>.
pub fn partuuid(signature: u32, number: u8) -> String {
    format!("{signature:08x}-{number:02x}")
}

/// cmdline.txt with its @PARTUUID@ (the disk signature the root partition is found by) filled in.
pub fn cmdline(template: &str, signature: u32) -> String {
    let id = partuuid(signature, 2);
    let one_line: Vec<&str> =
        template.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    one_line.join(" ").replace("@PARTUUID@-02", &id).replace("@PARTUUID@", &id[..8]) + "\n"
}

/// The first of the device folders (the device itself, then what it extends) that has `boot/<name>`.
fn boot_file(c: &Config, name: &str) -> Option<PathBuf> {
    c.device_dirs().into_iter().rev().map(|d| d.join("boot").join(name)).find(|p| p.is_file())
}

/// Files of the boot partition that come from the packages in the root image (/boot).
fn firmware_file(name: &str) -> bool {
    name == "vmlinuz-rpi"
        || (name.starts_with("start4") && name.ends_with(".elf"))
        || (name.starts_with("fixup4") && name.ends_with(".dat"))
        || (name.starts_with("bcm2711-") && name.ends_with(".dtb"))
}

fn fail<E: std::fmt::Display>(what: &str) -> impl Fn(E) -> String + '_ {
    move |e| format!("{what}: {e}")
}

/// Copies `src` into `dst` at `offset`, leaving out whole blocks of zeros (a sparse image stays small on disk).
fn copy_sparse(src: &Path, dst: &mut File, offset: u64) -> Result<u64> {
    let mut f = File::open(src).map_err(fail(&src.display().to_string()))?;
    let len = f.metadata().map_err(fail("stat"))?.len();
    let mut block = vec![0u8; MIB as usize];
    let mut at = 0;
    while at < len {
        let n = ((len - at) as usize).min(block.len());
        f.read_exact(&mut block[..n]).map_err(fail("read"))?;
        if block[..n].iter().any(|b| *b != 0) {
            dst.seek(SeekFrom::Start(offset + at))
                .and_then(|_| dst.write_all(&block[..n]))
                .map_err(fail("write"))?;
        }
        at += n as u64;
    }
    Ok(len)
}

/// The FAT32 boot partition as a file.
fn boot_volume(c: &Config, root_img: &Path, signature: u32, to: &Path) -> Result<()> {
    let tmp = c.base.join("sdcard-boot");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(fail("tmp"))?;
    // /boot of the root image (the kernel and firmware packages put their files there)
    let o = Command::new("debugfs")
        .arg("-R")
        .arg(format!("rdump /boot {}", tmp.display()))
        .arg(root_img)
        .output()
        .map_err(fail("debugfs"))?;
    let boot = tmp.join("boot");
    if !boot.join("vmlinuz-rpi").is_file() {
        return Err(format!(
            "no /boot/vmlinuz-rpi in {} (is linux-rpi in the device's packages.txt?) {}",
            root_img.display(),
            String::from_utf8_lossy(&o.stderr)
        ));
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(to)
        .map_err(fail(&to.display().to_string()))?;
    file.set_len(BOOT_SIZE).map_err(fail("size"))?;
    let mut buf = fscommon::BufStream::new(file);
    let label = *b"TAUNUS     ";
    fatfs::format_volume(
        &mut buf,
        fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32).volume_label(label),
    )
    .map_err(fail("format"))?;
    let fs = fatfs::FileSystem::new(buf, fatfs::FsOptions::new()).map_err(fail("fat"))?;
    {
        let root = fs.root_dir();
        let put = |dir: &fatfs::Dir<_>, name: &str, data: &[u8]| -> Result<()> {
            let mut f = dir.create_file(name).map_err(fail(name))?;
            f.write_all(data).map_err(fail(name))
        };
        let mut n = 0;
        for e in std::fs::read_dir(&boot).map_err(fail("/boot"))?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_file() && firmware_file(&name) {
                put(&root, &name, &std::fs::read(e.path()).map_err(fail(&name))?)?;
                n += 1;
            }
        }
        let overlays = root.create_dir("overlays").map_err(fail("overlays"))?;
        for e in std::fs::read_dir(boot.join("overlays")).map_err(fail("/boot/overlays"))?.flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".dtbo") || name == "overlay_map.dtb" {
                put(&overlays, &name, &std::fs::read(e.path()).map_err(fail(&name))?)?;
            }
        }
        let config = boot_file(c, "config.txt")
            .ok_or_else(|| format!("devices/{}/boot/config.txt is missing", c.device))?;
        put(&root, "config.txt", &std::fs::read(&config).map_err(fail("config.txt"))?)?;
        let template = boot_file(c, "cmdline.txt")
            .ok_or_else(|| format!("devices/{}/boot/cmdline.txt is missing", c.device))?;
        let template = std::fs::read_to_string(&template).map_err(fail("cmdline.txt"))?;
        put(&root, "cmdline.txt", cmdline(&template, signature).as_bytes())?;
        eprintln!(
            "  boot partition: {n} firmware files, kernel, overlays, config.txt, cmdline.txt"
        );
    }
    fs.unmount().map_err(fail("unmount"))?;
    patch_hidden_sectors(to, (FIRST / SECTOR) as u32)?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

/// `fatfs` formats the boot volume as a standalone disk, so BPB_HiddSec (sectors before this partition) comes out 0.
/// Once the volume is embedded in the SD card image at `hidden`, the Pi's firmware reads clusters at an absolute LBA
/// computed from that field and fails ("unable to read partition as FAT") unless it matches. Patch it in the boot
/// sector and its backup (BPB_BkBootSec) after formatting: offset 28, a 4 byte little-endian sector count.
fn patch_hidden_sectors(path: &Path, hidden: u32) -> Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(path).map_err(fail("open"))?;
    let mut boot = [0u8; 512];
    f.read_exact(&mut boot).map_err(fail("read boot sector"))?;
    let bps = u16::from_le_bytes([boot[11], boot[12]]) as u64;
    let backup = u16::from_le_bytes([boot[50], boot[51]]);
    for sector in [0u64].into_iter().chain((backup != 0 && backup != 0xFFFF).then(|| backup as u64))
    {
        f.seek(SeekFrom::Start(sector * bps + 28)).map_err(fail("seek"))?;
        f.write_all(&hidden.to_le_bytes()).map_err(fail("write"))?;
    }
    Ok(())
}

fn sectors(bytes: u64) -> Result<u32> {
    u32::try_from(bytes / SECTOR)
        .map_err(|_| "partition too large for a DOS partition table".into())
}

/// out/sdcard-<device>[-debug].<ext>
fn out(c: &Config, ext: &str) -> PathBuf {
    c.out.join(format!("sdcard-{}{}.{ext}", c.device, if c.debug { "-debug" } else { "" }))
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
    // the disk signature (so the kernel command line can name the root partition): from the root image's hash
    let signature = u32::from_str_radix(&hash[..8], 16).map_err(fail("signature"))? | 1;
    let boot = c.base.join("sdcard-boot.fat");
    boot_volume(c, &root_img, signature, &boot)?;
    let data = c.base.join("sdcard-data.ext4");
    let _ = std::fs::remove_file(&data);
    run::run(
        Command::new("mkfs.ext4")
            .args(["-q", "-F", "-L", &data_label, "-E", "root_owner=0:0"])
            .arg(&data)
            .arg(format!("{}M", DATA_SIZE / MIB)),
    )?;
    let root_size =
        std::fs::metadata(&root_img).map_err(fail("root image"))?.len().div_ceil(MIB) * MIB;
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
    let _ = std::fs::remove_file(&img);
    let mut disk = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&img)
        .map_err(fail(&img.display().to_string()))?;
    disk.set_len(total).map_err(fail("size"))?;
    disk.write_all(&table).map_err(fail("mbr"))?;
    copy_sparse(&boot, &mut disk, p1)?;
    copy_sparse(&root_img, &mut disk, p2)?;
    copy_sparse(&data, &mut disk, p3)?;
    disk.sync_all().map_err(fail("sync"))?;
    drop(disk);
    let _ = std::fs::remove_file(&boot);
    let _ = std::fs::remove_file(&data);
    say("compress");
    let gzip = if run::found("pigz") { "pigz" } else { "gzip" };
    let mut z = Command::new(gzip);
    if gzip == "pigz" {
        z.args(["-p", &run::cores().to_string()]);
    }
    run::run(z.args(["-1", "-k", "-f"]).arg(&img))?;
    std::fs::write(out(c, "sha256"), format!("{}\n", run::sha256_file(&gz)?))
        .map_err(fail("sha256"))?;
    stamps.save(&step, &hash)?;
    say(&format!(
        "done: {} ({} MiB, PARTUUID {})",
        img.display(),
        total / MIB,
        partuuid(signature, 2)
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_sectors_patched_in_boot_and_backup() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("boot.fat");
        let file =
            OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&p).unwrap();
        file.set_len(BOOT_SIZE).unwrap();
        let mut buf = fscommon::BufStream::new(file);
        fatfs::format_volume(
            &mut buf,
            fatfs::FormatVolumeOptions::new().fat_type(fatfs::FatType::Fat32),
        )
        .unwrap();
        drop(buf);
        patch_hidden_sectors(&p, 2048).unwrap();
        let mut f = File::open(&p).unwrap();
        let mut boot = [0u8; 512];
        f.read_exact(&mut boot).unwrap();
        assert_eq!(u32::from_le_bytes(boot[28..32].try_into().unwrap()), 2048);
        let backup = u16::from_le_bytes([boot[50], boot[51]]);
        assert_ne!(backup, 0, "a formatted volume has a backup boot sector");
        f.seek(SeekFrom::Start(backup as u64 * 512)).unwrap();
        let mut bb = [0u8; 512];
        f.read_exact(&mut bb).unwrap();
        assert_eq!(u32::from_le_bytes(bb[28..32].try_into().unwrap()), 2048);
    }

    #[test]
    fn partition_table() {
        let t = mbr(
            0xDEADBEEF,
            &[
                Part { kind: 0x0c, start: 2048, sectors: 524288 },
                Part { kind: 0x83, start: 526336, sectors: 100 },
            ],
        );
        assert_eq!(&t[0x1B8..0x1BC], &[0xEF, 0xBE, 0xAD, 0xDE]);
        assert_eq!(t[0x1BE + 4], 0x0c);
        assert_eq!(u32::from_le_bytes(t[0x1BE + 8..0x1BE + 12].try_into().unwrap()), 2048);
        assert_eq!(u32::from_le_bytes(t[0x1CE + 8..0x1CE + 12].try_into().unwrap()), 526336);
        assert_eq!(t[0x1DE + 4], 0, "no third partition");
        assert_eq!(&t[510..], &[0x55, 0xAA]);
    }

    #[test]
    fn the_kernel_names_partitions_by_signature_and_number() {
        assert_eq!(partuuid(0xDEADBEEF, 2), "deadbeef-02");
        assert_eq!(partuuid(0x1, 2), "00000001-02");
    }

    #[test]
    fn command_line() {
        let t = "# comment\nroot=PARTUUID=@PARTUUID@-02 rootwait\n\n  init=/init\n";
        assert_eq!(cmdline(t, 0xABCDEF12), "root=PARTUUID=abcdef12-02 rootwait init=/init\n");
    }

    #[test]
    fn firmware_files() {
        assert!(
            firmware_file("vmlinuz-rpi")
                && firmware_file("start4.elf")
                && firmware_file("fixup4.dat")
        );
        assert!(
            firmware_file("bcm2711-rpi-4-b.dtb")
                && !firmware_file("bcm2712-rpi-5-b.dtb")
                && !firmware_file("start.elf")
        );
    }

    #[test]
    fn sparse_copy_skips_zero_blocks() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        let mut data = vec![0u8; 3 * MIB as usize];
        data[MIB as usize + 5] = 7;
        std::fs::write(&src, &data).unwrap();
        let mut dst = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(d.path().join("dst"))
            .unwrap();
        dst.set_len(10 * MIB).unwrap();
        assert_eq!(copy_sparse(&src, &mut dst, 2 * MIB).unwrap(), 3 * MIB);
        let mut back = vec![0u8; 10 * MIB as usize];
        dst.seek(SeekFrom::Start(0)).unwrap();
        dst.read_exact(&mut back).unwrap();
        assert_eq!(back[(3 * MIB) as usize + 5], 7);
        assert_eq!(back.iter().filter(|b| **b != 0).count(), 1);
    }
}
