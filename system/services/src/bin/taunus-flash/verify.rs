//! Phase 1: everything is checked before the system partition is touched.
use crate::die;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use taunus_device::Profile;
use taunus_system::flash::{self, PROGRESS_FILE};

fn read_sum(p: &Path) -> String {
    let t = std::fs::read_to_string(p).unwrap_or_else(|e| die(&format!("{}: {e}", p.display())));
    flash::parse_sum(&t).unwrap_or_else(|| die(&format!("{}: no sha256", p.display())))
}

/// The device profile and the file it came from.
pub fn profile(dir: &Path) -> (Option<PathBuf>, Profile) {
    // the profile of the image being installed, when the update brought it (an older system may
    // have none)
    let profile_file = [dir.join("device.toml"), PathBuf::from(taunus_device::PATH)]
        .into_iter()
        .find(|p| p.exists());
    let profile = profile_file
        .as_deref()
        .ok_or_else(|| "no device profile".to_string())
        .and_then(|p| taunus_device::Profile::load(p).map_err(|e| e.to_string()))
        .unwrap_or_else(|e| die(&e));
    (profile_file, profile)
}

/// Unpacked size and sha256 of system.img.gz (`gz`), which must fit on `sys`.
pub fn system_image(dir: &Path, gz: &Path, sys: &Path) -> (u64, String) {
    let want = read_sum(&dir.join("system.sha256"));
    let mut f = File::open(gz).unwrap_or_else(|e| die(&format!("{}: {e}", gz.display())));
    let gzsize = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut tail = [0u8; 4];
    if f.seek(SeekFrom::End(-4)).and_then(|_| f.read_exact(&mut tail)).is_err() {
        die("system.img.gz is too short");
    }
    let part_size =
        taunus_system::block::size(sys).unwrap_or_else(|e| die(&format!("{}: {e}", sys.display())));
    let size = flash::check_image(&tail, part_size).unwrap_or_else(|e| die(&e));
    let _ = f.seek(SeekFrom::Start(0));
    // one pass unpacks and checksums it (a corrupt file fails here too); the shell's update popup
    // shows the progress
    let _ = std::fs::write(PROGRESS_FILE, "0\n");
    let mut shown = 0;
    let got = flash::unpack(std::io::BufReader::with_capacity(1 << 20, f), None, |c, _| {
        let p = flash::percent(c, gzsize);
        if p != shown {
            shown = p;
            let _ = std::fs::write(PROGRESS_FILE, format!("{p}\n"));
        }
    });
    let (got, n) = got.unwrap_or_else(|e| die(&format!("system.img.gz corrupt: {e}")));
    let _ = std::fs::write(PROGRESS_FILE, "100\n");
    if got != want || n != size {
        die(&format!("system image sha256 mismatch ({got}, {n} bytes)"));
    }
    println!("system image ok: {size} bytes, {want}");
    (size, want)
}

/// boot.img, when the update has one: verified, written to `boot` and read back.
pub fn write_boot(dir: &Path, boot: &Path) {
    let bimg = dir.join("boot.img");
    if !bimg.exists() {
        return;
    }
    let bwant = read_sum(&dir.join("boot.sha256"));
    let data = std::fs::read(&bimg).unwrap_or_else(|e| die(&format!("boot.img: {e}")));
    if flash::sha_prefix(&data[..], data.len() as u64, |_| {}).ok().as_deref()
        != Some(bwant.as_str())
    {
        die("boot.img sha256 mismatch");
    }
    let w = OpenOptions::new().write(true).open(boot).and_then(|mut b| {
        b.write_all(&data)?;
        b.sync_all()
    });
    if let Err(e) = w {
        die(&format!("writing {}: {e}", boot.display()));
    }
    let back = File::open(boot).and_then(|b| flash::sha_prefix(b, data.len() as u64, |_| {}));
    if back.ok().as_deref() != Some(bwant.as_str()) {
        die("boot write verify failed");
    }
    println!("boot written and verified");
}
