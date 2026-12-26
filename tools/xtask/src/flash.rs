//! Flash Taunus onto an Echo Show 8 2nd gen (athena) sitting in TWRP (fallback when there is no
//! working system). Writes ONLY the boot and system partitions (restore: and vendor). Never
//! lk/tee/preloader/recovery, so TWRP stays and the unit can always be restored from the stock
//! backup.
use crate::config::Config;
use crate::run::{self, say, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, Stdio};

/// TWRP's adbd has no exec-in and /tmp is RAM (about 970 MB): the image goes in pieces, each
/// gzipped, checked, and unpacked onto its place in the partition before the next one is sent.
const CHUNK_MIB: u64 = 256;

fn shell(line: &str) -> Result<String> {
    Ok(run::output(Command::new("adb").args(["shell", line]))?.replace('\r', ""))
}

fn first_word(s: &str) -> &str {
    s.split_whitespace().next().unwrap_or("")
}

fn need_twrp() -> Result<()> {
    let state = Command::new("adb").arg("get-state").output().map_err(|e| format!("adb: {e}"))?;
    if String::from_utf8_lossy(&state.stdout).trim() != "recovery" {
        return Err("device not in TWRP (adb get-state != recovery)".into());
    }
    (shell("getprop ro.product.device")?.trim() == "athena")
        .then_some(())
        .ok_or_else(|| "not an athena".into())
}

fn compress(image: &Path, offset: u64, to: &Path) -> Result<()> {
    let fail = |e: std::io::Error| format!("{}: {e}", image.display());
    let mut from = File::open(image).map_err(fail)?;
    from.seek(SeekFrom::Start(offset)).map_err(fail)?;
    let out = File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let gzip = if run::found("pigz") { "pigz" } else { "gzip" };
    let mut z = Command::new(gzip)
        .args(["-1", "-c"])
        .stdin(Stdio::piped())
        .stdout(out)
        .spawn()
        .map_err(|e| format!("{gzip}: {e}"))?;
    let mut pipe = z.stdin.take().ok_or("no pipe")?;
    std::io::copy(&mut from.take(CHUNK_MIB << 20), &mut pipe).map_err(fail)?;
    drop(pipe);
    let st = z.wait().map_err(|e| format!("{gzip}: {e}"))?;
    st.success().then_some(()).ok_or_else(|| format!("{gzip} failed ({st})"))
}

fn write_part(image: &Path, part: &str, tmp: &Path) -> Result<()> {
    let dev = format!("/dev/block/by-name/{part}");
    let size = std::fs::metadata(image).map_err(|e| format!("{}: {e}", image.display()))?.len();
    let room: u64 = shell(&format!("blockdev --getsize64 {dev}"))?
        .trim()
        .parse()
        .map_err(|_| format!("size of {part} unknown"))?;
    if size > room {
        return Err(format!("{} ({size}) larger than {part} ({room})", image.display()));
    }
    say(&format!("{part} <- {} ({size} bytes)", image.display()));
    let want = run::sha256_file(image)?;
    let pieces = size.div_ceil(CHUNK_MIB << 20);
    let remote = format!("/tmp/{part}.piece.gz");
    for i in 0..pieces {
        eprint!("\r   piece {}/{pieces}", i + 1);
        compress(image, i * (CHUNK_MIB << 20), tmp)?;
        run::output(Command::new("adb").arg("push").arg(tmp).arg(&remote))?;
        if first_word(&shell(&format!("sha256sum {remote}"))?) != run::sha256_file(tmp)? {
            return Err(format!("push corrupted ({part} piece {i})"));
        }
        // a block device is never truncated: no conv=notrunc, which some TWRP dd builds refuse
        let done = shell(&format!(
            "gunzip -c {remote} | dd of={dev} bs=1048576 seek={} 2>/tmp/dd.err \
             && echo written; sync; rm {remote}",
            i * CHUNK_MIB
        ))?;
        if !done.contains("written") {
            eprintln!();
            return Err(format!("writing {part} piece {i} failed: {}", shell("cat /tmp/dd.err")?));
        }
    }
    eprintln!();
    // dd in whole blocks: TWRP's `head -c` fails beyond 2 GiB
    let bs = [1u64 << 20, 4096, 512, 1].into_iter().find(|b| size % b == 0).unwrap_or(1);
    if first_word(&shell(&format!(
        "dd if={dev} bs={bs} count={} 2>/dev/null | sha256sum",
        size / bs
    ))?) != want
    {
        return Err(format!("verify failed after writing {part}"));
    }
    eprintln!("   ok, verified");
    Ok(())
}

fn write(parts: &[(&Path, &str)], tmp: &Path) -> Result<()> {
    need_twrp()?;
    let r = parts.iter().try_for_each(|(image, part)| write_part(image, part, tmp));
    let _ = std::fs::remove_file(tmp);
    r?;
    eprintln!("done. reboot with: adb reboot");
    Ok(())
}

pub fn images(c: &Config) -> Result<()> {
    if c.device != "athena" {
        return Err(format!(
            "{}: DEVICE={}, but flash installs athena images (TAUNUS_BUILD_CONF?)",
            c.conf_file.display(),
            c.device
        ));
    }
    let (boot, root) = (c.out.join("boot.img"), c.rootfs("img"));
    if !boot.is_file() || !root.is_file() {
        return Err("build first (cargo xtask all)".into());
    }
    write(&[(&boot, "boot"), (&root, "system")], &c.out.join("flash-piece.gz"))
}

/// Stock boot, system and vendor from a backup.
pub fn restore(dir: &Path) -> Result<()> {
    let files = ["boot", "system", "vendor"].map(|p| (dir.join(format!("{p}.img")), p));
    if let Some((f, _)) = files.iter().find(|(f, _)| !f.is_file()) {
        return Err(format!("no {}", f.display()));
    }
    let parts: Vec<(&Path, &str)> = files.iter().map(|(f, p)| (f.as_path(), *p)).collect();
    write(&parts, &std::env::temp_dir().join("taunus-flash-piece.gz"))
}
