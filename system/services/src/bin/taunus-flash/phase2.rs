//! Phase 2: from RAM, with / read-only.
use crate::{log_to, reboot, R};
use std::fs::{File, OpenOptions};
use taunus_system::flash::{self, IO_FILE};

/// Write the image, read it back, reboot. Runs from /run only: / is read-only and being
/// overwritten.
pub fn run(a: &[String]) -> ! {
    let rlog = format!("{R}/log");
    log_to(&rlog);
    let (Some(sys), Some(gz), Some(size), Some(want)) =
        (a.first(), a.get(1), a.get(2).and_then(|s| s.parse::<u64>().ok()), a.get(3))
    else {
        // nothing written: start the old system again
        println!("phase2: bad arguments {a:?}");
        reboot(&rlog)
    };
    println!("phase2: writing {sys}");
    let mut ok = false;
    for attempt in 1..=2 {
        let r = write_image(sys, gz, size).and_then(|_| {
            let mut last = 0;
            File::open(sys).and_then(|d| {
                flash::sha_prefix(d, size, |n| {
                    if n - last >= 8 << 20 || n == size {
                        last = n;
                        let _ = std::fs::write(IO_FILE, format!("{size} {n}\n"));
                    }
                })
            })
        });
        match r {
            Ok(got) if &got == want => {
                ok = true;
                break;
            }
            Ok(got) => println!("verify failed (try {attempt}): {got}"),
            Err(e) => println!("write failed (try {attempt}): {e}"),
        }
    }
    println!("phase2: done ok={}, rebooting", ok as u8);
    reboot(&rlog)
}

fn write_image(sys: &str, gz: &str, size: u64) -> std::io::Result<()> {
    let mut dev = OpenOptions::new().write(true).open(sys)?;
    let src = std::io::BufReader::with_capacity(1 << 20, File::open(gz)?);
    let mut last = 0;
    let (_, n) = flash::unpack(src, Some(&mut dev), |_, n| {
        if n - last >= 8 << 20 {
            last = n;
            let _ = std::fs::write(IO_FILE, format!("{n} 0\n"));
        }
    })?;
    dev.sync_all()?;
    let _ = std::fs::write(IO_FILE, format!("{n} 0\n"));
    if n != size {
        return Err(std::io::Error::other(format!("{n} bytes unpacked, {size} expected")));
    }
    Ok(())
}
