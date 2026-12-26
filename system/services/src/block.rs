//! Partitions by GPT name, ext4 labels, sizes: what findfs and blockdev did.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// /dev/<partition> of `disk` whose GPT name is `name`, looked up in `sys_block`
/// (/sys/class/block).
pub fn partition_in(sys_block: &Path, disk: &str, name: &str) -> Option<PathBuf> {
    let mut parts: Vec<String> = std::fs::read_dir(sys_block)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            n.strip_prefix(disk).is_some_and(|r| {
                r.trim_start_matches('p').bytes().all(|b| b.is_ascii_digit()) && !r.is_empty()
            })
        })
        .collect();
    parts.sort();
    let want = format!("PARTNAME={name}");
    parts
        .into_iter()
        .find(|p| {
            std::fs::read_to_string(sys_block.join(p).join("uevent"))
                .is_ok_and(|u| u.lines().any(|l| l == want))
        })
        .map(|p| PathBuf::from("/dev").join(p))
}

/// The partition whose ext2/3/4 label is `label`, looked up under `dev`: on `disk` (listed in
/// `sys_block`) first, then on any other disk (a Raspberry Pi booted from a USB drive has its
/// system there, not on the SD card slot's disk).
pub fn partition_by_label_in(
    sys_block: &Path,
    dev: &Path,
    disk: &str,
    label: &str,
) -> Option<PathBuf> {
    let all: Vec<String> = std::fs::read_dir(sys_block)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let is_part = |n: &String| {
        n.chars().last().is_some_and(|c| c.is_ascii_digit())
            && sys_block.join(n).join("partition").exists()
    };
    let mut parts: Vec<String> = all
        .into_iter()
        .filter(|n| {
            is_part(n)
                || n.strip_prefix(disk).is_some_and(|r| {
                    r.trim_start_matches('p').bytes().all(|b| b.is_ascii_digit()) && !r.is_empty()
                })
        })
        .collect();
    // the named disk's partitions first
    parts.sort_by_key(|n| (!n.starts_with(disk), n.clone()));
    parts.into_iter().map(|p| dev.join(p)).find(|d| ext4_label(d).as_deref() == Some(label))
}

/// The partition `name` of the profile's disk: by GPT name; on a disk without names (an SD card
/// with a DOS partition table) the system and user partitions are found by the ext4 labels the
/// profile gives.
pub fn partition(s: &taunus_device::Storage, name: &str) -> Option<PathBuf> {
    let sys_block = Path::new("/sys/class/block");
    partition_in(sys_block, &s.disk, name).or_else(|| {
        let label = if name == s.system {
            &s.root_label
        } else if name == s.userdata {
            &s.data_label
        } else {
            return None;
        };
        partition_by_label_in(sys_block, Path::new("/dev"), &s.disk, label)
    })
}

/// The label of an ext2/3/4 filesystem on `dev` (None: none there).
pub fn ext4_label(dev: &Path) -> Option<String> {
    let mut f = std::fs::File::open(dev).ok()?;
    let mut sb = [0u8; 1024];
    f.seek(SeekFrom::Start(1024)).ok()?;
    f.read_exact(&mut sb).ok()?;
    ext4_label_of(&sb)
}

/// From the 1 KiB superblock: magic 0xEF53 at 0x38, the volume name at 0x78 (16 bytes).
pub fn ext4_label_of(sb: &[u8]) -> Option<String> {
    if sb.len() < 0x88 || u16::from_le_bytes([sb[0x38], sb[0x39]]) != 0xEF53 {
        return None;
    }
    let name = &sb[0x78..0x88];
    let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
    Some(String::from_utf8_lossy(&name[..end]).into_owned())
}

/// Size of a block device in bytes (BLKGETSIZE64).
pub fn size(dev: &Path) -> std::io::Result<u64> {
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(dev)?;
    let mut n: u64 = 0;
    const BLKGETSIZE64: libc::c_ulong = 0x80081272;
    if unsafe { libc::ioctl(f.as_raw_fd(), BLKGETSIZE64 as _, &mut n) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partitions_by_name() {
        let d = tempfile::tempdir().unwrap();
        let mk = |n: &str, name: &str| {
            std::fs::create_dir_all(d.path().join(n)).unwrap();
            std::fs::write(
                d.path().join(n).join("uevent"),
                format!("MAJOR=179\nDEVNAME={n}\nPARTNAME={name}\n"),
            )
            .unwrap();
        };
        mk("mmcblk0p3", "boot");
        mk("mmcblk0p12", "system");
        mk("mmcblk0p13", "userdata");
        mk("mmcblk1p1", "userdata");
        mk("mmcblk0boot0", "userdata");
        assert_eq!(
            partition_in(d.path(), "mmcblk0", "userdata"),
            Some(PathBuf::from("/dev/mmcblk0p13"))
        );
        assert_eq!(
            partition_in(d.path(), "mmcblk0", "system"),
            Some(PathBuf::from("/dev/mmcblk0p12"))
        );
        assert_eq!(partition_in(d.path(), "mmcblk0", "system2"), None);
        // sda1 style disks
        mk("sda2", "root");
        assert_eq!(partition_in(d.path(), "sda", "root"), Some(PathBuf::from("/dev/sda2")));
    }

    #[test]
    fn partitions_by_label_when_there_are_no_names() {
        let d = tempfile::tempdir().unwrap();
        let (sys, dev) = (d.path().join("sys"), d.path().join("dev"));
        std::fs::create_dir_all(&dev).unwrap();
        let fs = |label: &str| {
            let mut whole = vec![0u8; 1024 + 1024];
            whole[1024 + 0x38] = 0x53;
            whole[1024 + 0x39] = 0xEF;
            whole[1024 + 0x78..1024 + 0x78 + label.len()].copy_from_slice(label.as_bytes());
            whole
        };
        for (n, label) in
            [("mmcblk0p1", ""), ("mmcblk0p2", "rpi4-root"), ("mmcblk0p3", "rpi4-data")]
        {
            std::fs::create_dir_all(sys.join(n)).unwrap();
            std::fs::write(dev.join(n), if label.is_empty() { vec![0u8; 2048] } else { fs(label) })
                .unwrap();
        }
        assert_eq!(
            partition_by_label_in(&sys, &dev, "mmcblk0", "rpi4-data"),
            Some(dev.join("mmcblk0p3"))
        );
        assert_eq!(
            partition_by_label_in(&sys, &dev, "mmcblk0", "rpi4-root"),
            Some(dev.join("mmcblk0p2"))
        );
        assert_eq!(partition_by_label_in(&sys, &dev, "mmcblk0", "other"), None);
        // not on the named disk: booted from a USB drive (the kernel marks partitions with a
        // `partition` file)
        std::fs::create_dir_all(sys.join("sda2")).unwrap();
        std::fs::write(sys.join("sda2/partition"), "2\n").unwrap();
        std::fs::write(dev.join("sda2"), fs("usb-root")).unwrap();
        assert_eq!(
            partition_by_label_in(&sys, &dev, "mmcblk0", "usb-root"),
            Some(dev.join("sda2"))
        );
        // the named disk wins when both have the label
        std::fs::write(dev.join("mmcblk0p2"), fs("usb-root")).unwrap();
        assert_eq!(
            partition_by_label_in(&sys, &dev, "mmcblk0", "usb-root"),
            Some(dev.join("mmcblk0p2"))
        );
    }

    #[test]
    fn superblock_label() {
        let mut sb = vec![0u8; 1024];
        assert_eq!(ext4_label_of(&sb), None);
        sb[0x38] = 0x53;
        sb[0x39] = 0xEF;
        sb[0x78..0x78 + 11].copy_from_slice(b"athena-data");
        assert_eq!(ext4_label_of(&sb).as_deref(), Some("athena-data"));
        let d = tempfile::tempdir().unwrap();
        let img = d.path().join("img");
        let mut whole = vec![0u8; 1024];
        whole.extend_from_slice(&sb);
        std::fs::write(&img, whole).unwrap();
        assert_eq!(ext4_label(&img).as_deref(), Some("athena-data"));
    }
}
