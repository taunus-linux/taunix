//! Stop every process before the system partition is overwritten (taunus-flash). One path lookup on
//! the old root during the write makes ext4 record an error in the superblock just written, and the
//! image no longer verifies.
use std::path::Path;
use std::time::{Duration, Instant};

/// Userspace processes in `proc` other than init and `me`. Kernel threads and zombies (empty
/// cmdline) do not count.
pub fn others(proc: &Path, me: u32) -> Vec<u32> {
    let Ok(dir) = std::fs::read_dir(proc) else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| pid != 1 && pid != me)
        .filter(|pid| {
            std::fs::read(proc.join(pid.to_string()).join("cmdline")).is_ok_and(|c| !c.is_empty())
        })
        .collect()
}

/// busybox init starts no `respawn` entry again (tty1's autologin) until SIGCONT; the reboot comes
/// first.
pub fn pause_init() {
    unsafe { libc::kill(1, libc::SIGTSTP) };
}

/// SIGTERM, then SIGKILL, to everything but init and this process. Returns what is still there.
pub fn stop_all() -> Vec<u32> {
    let mut left = Vec::new();
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        // -1: every process we may signal, except init and the caller
        unsafe { libc::kill(-1, signal) };
        let start = Instant::now();
        loop {
            left = others(Path::new("/proc"), std::process::id());
            if left.is_empty() || start.elapsed() > Duration::from_secs(3) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if left.is_empty() {
            break;
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn others_skips_init_self_kernel_threads_and_non_pids() {
        let d = tempfile::tempdir().unwrap();
        for (name, cmdline) in
            [("1", "init"), ("7", ""), ("40", "agetty"), ("41", "taunus-flash"), ("self", "x")]
        {
            std::fs::create_dir(d.path().join(name)).unwrap();
            std::fs::write(d.path().join(name).join("cmdline"), cmdline).unwrap();
        }
        assert_eq!(others(d.path(), 41), vec![40]);
    }
}
