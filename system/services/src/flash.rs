//! taunus-flash's checks: the image's size and checksum, the boot image, what may run once / is
//! read-only.
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::path::Path;

/// The splash reads the second phase's progress here: "WRITTEN READ" in bytes (writing, then
/// reading back).
pub const IO_FILE: &str = "/run/taunus-flash.io";
/// The shell's update popup reads the first phase's percentage here.
pub const PROGRESS_FILE: &str = "/run/taunus-update-progress";

/// The checksum in a `sha256sum` line ("<hex>  <name>").
pub fn parse_sum(text: &str) -> Option<String> {
    let s = text.split_whitespace().next()?.to_ascii_lowercase();
    (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s)
}

/// The size of the unpacked data: the gzip trailer's last 4 bytes (ISIZE, mod 2^32; the images are
/// under 4 GB).
pub fn gzip_isize(tail: &[u8]) -> Option<u64> {
    let t: [u8; 4] = tail.get(tail.len().checked_sub(4)?..)?.try_into().ok()?;
    Some(u32::from_le_bytes(t) as u64)
}

pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// Counts what passes through (the progress of a read).
pub struct Counted<R> {
    pub inner: R,
    pub n: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.n += k as u64;
        Ok(k)
    }
}

/// Unpack a gzip stream into `out` (None: only checksum it). Returns (sha256 hex, bytes). `tick`
/// gets the number of compressed bytes read so far, after each chunk.
pub fn unpack(
    gz: impl Read,
    mut out: Option<&mut dyn Write>,
    mut tick: impl FnMut(u64, u64),
) -> io::Result<(String, u64)> {
    let mut src = flate2::read::MultiGzDecoder::new(Counted { inner: gz, n: 0 });
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let k = match src.read(&mut buf) {
            Ok(0) => break,
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        sha.update(&buf[..k]);
        if let Some(o) = out.as_deref_mut() {
            o.write_all(&buf[..k])?;
        }
        n += k as u64;
        tick(src.get_ref().n, n);
    }
    Ok((hex(&sha.finalize()), n))
}

/// sha256 of the first `len` bytes of `r`; `tick` gets the bytes read so far.
pub fn sha_prefix(mut r: impl Read, len: u64, mut tick: impl FnMut(u64)) -> io::Result<String> {
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut left = len;
    while left > 0 {
        let k = r.read(&mut buf[..left.min(1 << 20) as usize])?;
        if k == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("{} bytes short", left),
            ));
        }
        sha.update(&buf[..k]);
        left -= k as u64;
        tick(len - left);
    }
    Ok(hex(&sha.finalize()))
}

/// What the first phase checks before anything is written. `gz_tail`: the last bytes of
/// system.img.gz.
pub fn check_image(gz_tail: &[u8], partition_size: u64) -> Result<u64, String> {
    let size = gzip_isize(gz_tail).ok_or("system.img.gz is too short")?;
    if size == 0 {
        return Err("system.img.gz unpacks to nothing".into());
    }
    if size > partition_size {
        return Err(format!("image ({size}) larger than the system partition ({partition_size})"));
    }
    Ok(size)
}

/// An update only installs from /data (the push target that survives the rewrite).
pub fn on_data(dir: &Path) -> bool {
    dir.starts_with("/data") && dir != Path::new("/data")
}

/// A statically linked ELF (no PT_INTERP: no loader or libraries from the root filesystem). The
/// second phase runs while that filesystem is overwritten, so it must not need anything from it.
pub fn is_static_elf(b: &[u8]) -> bool {
    if b.len() < 64 || &b[..4] != b"\x7fELF" || b[4] != 2 || b[5] != 1 {
        return false; // 64-bit little endian only
    }
    let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]) as usize;
    let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
    let (phoff, phentsize, phnum) = (u64_at(0x20), u16_at(0x36), u16_at(0x38));
    if phentsize < 4 {
        return false;
    }
    (0..phnum).all(|i| {
        let o = phoff + i * phentsize;
        // PT_INTERP = 3
        o + 4 <= b.len() && u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) != 3
    }) && phoff + phnum * phentsize <= b.len()
}

/// Percentage of `done` of `total`, 0..=100.
pub fn percent(done: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    (done.min(total) * 100 / total) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::GzEncoder, Compression};

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn sums() {
        let s = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855  system.img\n";
        assert_eq!(
            parse_sum(s).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(parse_sum("abc  x"), None);
        assert_eq!(parse_sum(""), None);
        assert_eq!(parse_sum(&"g".repeat(64)), None);
    }

    #[test]
    fn unpack_checks_and_writes() {
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let z = gz(&data);
        assert_eq!(check_image(&z, 10_000_000), Ok(data.len() as u64));
        assert!(check_image(&z, 1000).unwrap_err().contains("larger"));
        assert!(check_image(&[1, 2], 1000).is_err());

        let want = hex(&Sha256::digest(&data));
        let mut ticks = 0;
        let mut last = 0;
        let (sum, n) = unpack(&z[..], None, |c, _| {
            ticks += 1;
            last = c
        })
        .unwrap();
        assert_eq!((sum.as_str(), n), (want.as_str(), data.len() as u64));
        assert!(ticks > 1 && last == z.len() as u64, "{ticks} {last}");

        let mut out = Vec::new();
        unpack(&z[..], Some(&mut out), |_, _| {}).unwrap();
        assert_eq!(out, data);
        // read back: the partition is bigger than the image
        out.extend_from_slice(&[0xff; 4096]);
        assert_eq!(sha_prefix(&out[..], data.len() as u64, |_| {}).unwrap(), want);
        assert!(sha_prefix(&data[..10], 11, |_| {}).is_err());

        // a corrupt file fails
        let mut bad = z.clone();
        let m = bad.len() / 2;
        bad[m] ^= 0x55;
        assert!(unpack(&bad[..], None, |_, _| {}).map(|(s, _)| s != want).unwrap_or(true));
        assert!(unpack(&z[..z.len() - 100], None, |_, _| {}).is_err());
    }

    #[test]
    fn only_from_data() {
        assert!(on_data(Path::new("/data/update")));
        assert!(!on_data(Path::new("/data")));
        assert!(!on_data(Path::new("/dataX/update")));
        assert!(!on_data(Path::new("/tmp/update")));
    }

    #[test]
    fn static_elf() {
        // the test binary itself is dynamically linked on the build host
        let me = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let dynamic = me.windows(b"/ld-".len()).any(|w| w == b"/ld-");
        assert_eq!(is_static_elf(&me), !dynamic);
        assert!(!is_static_elf(b"#!/bin/sh\n"));
        // a minimal 64-bit LE header with one PT_LOAD and with one PT_INTERP
        let mut h = vec![0u8; 64 + 56];
        h[..6].copy_from_slice(b"\x7fELF\x02\x01");
        h[0x20] = 64;
        h[0x36] = 56;
        h[0x38] = 1;
        h[64] = 1;
        assert!(is_static_elf(&h));
        h[64] = 3;
        assert!(!is_static_elf(&h));
        h[0x38] = 2; // program headers past the end
        h[64] = 1;
        assert!(!is_static_elf(&h));
    }

    #[test]
    fn percentages() {
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(50, 200), 25);
        assert_eq!(percent(300, 200), 100);
    }
}
