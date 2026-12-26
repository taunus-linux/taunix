//! The disk image itself: the DOS partition table and writing partitions into it.
use super::{fail, MIB, SECTOR};
use crate::run::Result;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// One partition table entry: type byte, start and length in 512 byte sectors.
pub struct Part {
    pub kind: u8,
    pub start: u32,
    pub sectors: u32,
}

/// A master boot record with the given disk signature and up to four partitions (LBA addressing;
/// CHS unused).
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

/// Copies `src` into `dst` at `offset`, leaving out whole blocks of zeros (a sparse image stays
/// small on disk).
pub fn copy_sparse(src: &Path, dst: &mut File, offset: u64) -> Result<u64> {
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

pub fn sectors(bytes: u64) -> Result<u32> {
    u32::try_from(bytes / SECTOR)
        .map_err(|_| "partition too large for a DOS partition table".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;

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
