//! The FAT boot partition the firmware reads, written without mounting anything.
use super::disk::partuuid;
use super::{fail, BOOT_SIZE, FIRST, SECTOR};
use crate::config::Config;
use crate::run::Result;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// cmdline.txt with its @PARTUUID@ (the disk signature the root partition is found by) filled in.
pub fn cmdline(template: &str, signature: u32) -> String {
    let id = partuuid(signature, 2);
    let one_line: Vec<&str> =
        template.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    one_line.join(" ").replace("@PARTUUID@-02", &id).replace("@PARTUUID@", &id[..8]) + "\n"
}

/// The first of the device folders (the device itself, then what it extends) that has
/// `boot/<name>`.
pub fn boot_file(c: &Config, name: &str) -> Option<PathBuf> {
    c.device_dirs().into_iter().rev().map(|d| d.join("boot").join(name)).find(|p| p.is_file())
}

/// Files of the boot partition that come from the packages in the root image (/boot).
fn firmware_file(name: &str) -> bool {
    name == "vmlinuz-rpi"
        || (name.starts_with("start4") && name.ends_with(".elf"))
        || (name.starts_with("fixup4") && name.ends_with(".dat"))
        || (name.starts_with("bcm2711-") && name.ends_with(".dtb"))
}

/// /boot of the root image (the kernel and firmware packages put their files there), in `tmp`.
fn read_boot(root_img: &Path, tmp: &Path) -> Result<PathBuf> {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).map_err(fail("tmp"))?;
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
    Ok(boot)
}

/// An empty FAT32 volume of the partition's size in the file `to`.
fn format_volume(to: &Path) -> Result<fscommon::BufStream<File>> {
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
    Ok(buf)
}

/// The firmware files, kernel, overlays and the device's config.txt and cmdline.txt.
fn fill<IO: fatfs::ReadWriteSeek>(
    c: &Config,
    boot: &Path,
    signature: u32,
    fs: &fatfs::FileSystem<IO>,
) -> Result<()> {
    let root = fs.root_dir();
    let put = |dir: &fatfs::Dir<_>, name: &str, data: &[u8]| -> Result<()> {
        let mut f = dir.create_file(name).map_err(fail(name))?;
        f.write_all(data).map_err(fail(name))
    };
    let mut n = 0;
    for e in std::fs::read_dir(boot).map_err(fail("/boot"))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.path().is_file() && firmware_file(&name) {
            put(&root, &name, &std::fs::read(e.path()).map_err(fail(&name))?)?;
            n += 1;
        }
    }
    let overlays = root.create_dir("overlays").map_err(fail("overlays"))?;
    for e in std::fs::read_dir(boot.join("overlays")).map_err(fail("/boot/overlays"))?.flatten() {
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
    eprintln!("  boot partition: {n} firmware files, kernel, overlays, config.txt, cmdline.txt");
    Ok(())
}

/// The FAT32 boot partition as a file.
pub fn volume(c: &Config, root_img: &Path, signature: u32, to: &Path) -> Result<()> {
    let tmp = c.base.join("sdcard-boot");
    let boot = read_boot(root_img, &tmp)?;
    let fs =
        fatfs::FileSystem::new(format_volume(to)?, fatfs::FsOptions::new()).map_err(fail("fat"))?;
    fill(c, &boot, signature, &fs)?;
    fs.unmount().map_err(fail("unmount"))?;
    patch_hidden_sectors(to, (FIRST / SECTOR) as u32)?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

/// `fatfs` formats the boot volume as a standalone disk, so BPB_HiddSec (sectors before this
/// partition) comes out 0. Once the volume is embedded in the SD card image at `hidden`, the Pi's
/// firmware reads clusters at an absolute LBA computed from that field and fails ("unable to read
/// partition as FAT") unless it matches. Patch it in the boot sector and its backup (BPB_BkBootSec)
/// after formatting: offset 28, a 4 byte little-endian sector count.
fn patch_hidden_sectors(path: &Path, hidden: u32) -> Result<()> {
    let mut f = OpenOptions::new().read(true).write(true).open(path).map_err(fail("open"))?;
    let mut boot = [0u8; 512];
    f.read_exact(&mut boot).map_err(fail("read boot sector"))?;
    let bps = u16::from_le_bytes([boot[11], boot[12]]) as u64;
    let backup = u16::from_le_bytes([boot[50], boot[51]]);
    for sector in
        [0u64].into_iter().chain((backup != 0 && backup != 0xFFFF).then_some(backup as u64))
    {
        f.seek(SeekFrom::Start(sector * bps + 28)).map_err(fail("seek"))?;
        f.write_all(&hidden.to_le_bytes()).map_err(fail("write"))?;
    }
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
}
