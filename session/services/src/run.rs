//! One service's process: start it in its folder, notice when it ends, restart it with growing
//! pauses, stop it.
use crate::manifest::Manifest;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Running this long counts as a good start: the pause before the next restart is back at its
/// shortest.
const HEALTHY: Duration = Duration::from_secs(60);
const STOP_GRACE: Duration = Duration::from_secs(3);

/// The pause before restart number `failures` (1, 2, 4 … 60 s).
pub fn backoff(failures: u32) -> Duration {
    Duration::from_secs(1u64 << failures.saturating_sub(1).min(6)).min(Duration::from_secs(60))
}

pub struct Service {
    pub manifest: Manifest,
    child: Option<(Child, Instant)>,
    failures: u32,
    next_start: Option<Instant>,
}

fn log_file(id: &str) -> std::io::Result<std::fs::File> {
    let path = std::env::temp_dir().join(format!("taunus-service-{id}.log"));
    // kept across restarts so a crash stays readable; started over once it is big
    let big = std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20);
    std::fs::OpenOptions::new().create(true).append(!big).write(true).truncate(big).open(path)
}

impl Service {
    pub fn new(manifest: Manifest) -> Service {
        Service { manifest, child: None, failures: 0, next_start: Some(Instant::now()) }
    }

    fn start(&mut self) {
        let m = &self.manifest;
        let started = log_file(&m.id).and_then(|log| {
            let mut cmd = Command::new(m.program());
            cmd.args(&m.exec[1..])
                .current_dir(&m.dir)
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log);
            // ends with the supervisor, so a restarted supervisor does not start it twice
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    libc::setsid();
                    Ok(())
                });
            }
            cmd.spawn()
        });
        match started {
            Ok(c) => {
                eprintln!("taunus-servicesd: {} started (pid {})", m.id, c.id());
                self.child = Some((c, Instant::now()));
                self.next_start = None;
            }
            Err(e) => {
                eprintln!("taunus-servicesd: {} cannot start: {e}", m.id);
                self.failed();
            }
        }
    }

    fn failed(&mut self) {
        self.failures += 1;
        self.next_start = self.manifest.restart.then(|| Instant::now() + backoff(self.failures));
    }

    /// Called about once a second: notices an end, starts when it is time.
    pub fn tick(&mut self) {
        self.reap();
        if self.child.is_none() && self.next_start.is_some_and(|t| Instant::now() >= t) {
            self.start();
        }
    }

    /// Notices that the process has ended, or that it can no longer be waited for.
    fn reap(&mut self) {
        let Some((c, since)) = &mut self.child else { return };
        let end = match c.try_wait() {
            Ok(None) => return,
            Ok(Some(status)) => format!("ended ({status})"),
            Err(e) => format!("lost ({e})"),
        };
        let ran = since.elapsed();
        eprintln!("taunus-servicesd: {} {end} after {}s", self.manifest.id, ran.as_secs());
        self.child = None;
        if ran >= HEALTHY {
            self.failures = 0;
        }
        self.failed();
    }

    #[cfg(test)]
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(|(c, _)| c.id())
    }

    /// SIGTERM to its process group, SIGKILL if any of it is still there after a moment.
    pub fn stop(mut self) {
        let Some((mut c, _)) = self.child.take() else { return };
        let pg = c.id() as i32;
        unsafe { libc::kill(-pg, libc::SIGTERM) };
        let until = Instant::now() + STOP_GRACE;
        while Instant::now() < until {
            // the leader reaped, and signal 0 finds nobody else in the group
            if matches!(c.try_wait(), Ok(Some(_))) && unsafe { libc::kill(-pg, 0) } != 0 {
                eprintln!("taunus-servicesd: {} stopped", self.manifest.id);
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        unsafe { libc::kill(-pg, libc::SIGKILL) };
        let _ = c.wait();
        eprintln!("taunus-servicesd: {} killed", self.manifest.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_grow_to_a_minute() {
        let s: Vec<u64> = (1..=9).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(s, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    fn service(dir: &std::path::Path, script: &str, restart: bool) -> Service {
        let d = dir.join("com.example.T");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("run.sh"), script).unwrap();
        let exec = r#"["sh", "run.sh"]"#;
        std::fs::write(
            d.join("service.json"),
            format!(r#"{{"id":"com.example.T","exec":{exec},"restart":{restart}}}"#),
        )
        .unwrap();
        Service::new(Manifest::read(&d).unwrap())
    }

    #[test]
    fn restarts_in_its_folder_and_stops() {
        let t = tempfile::tempdir().unwrap();
        // writes a line to a file in its folder, then ends
        let mut s = service(t.path(), "echo x >> count\n", true);
        let count = t.path().join("com.example.T/count");
        s.tick();
        let until = Instant::now() + Duration::from_secs(5);
        while std::fs::read_to_string(&count).map_or(0, |c| c.lines().count()) < 2
            && Instant::now() < until
        {
            s.tick();
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(
            std::fs::read_to_string(&count).unwrap().lines().count(),
            2,
            "restarted after 1 s"
        );

        let mut s = service(t.path(), "exec sleep 30\n", false);
        s.tick();
        let pid = s.pid().unwrap() as i32;
        let t0 = Instant::now();
        s.stop();
        assert!(t0.elapsed() < STOP_GRACE);
        assert_ne!(unsafe { libc::kill(pid, 0) }, 0, "gone");
    }

    #[test]
    fn stop_kills_members_that_ignore_sigterm() {
        let t = tempfile::tempdir().unwrap();
        let script = "(trap '' TERM; exec sleep 30) &\necho $! > child\nwait\n";
        let mut s = service(t.path(), script, false);
        s.tick();
        let child = t.path().join("com.example.T/child");
        let read = || std::fs::read_to_string(&child).ok()?.trim().parse::<i32>().ok();
        let until = Instant::now() + Duration::from_secs(5);
        while read().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        let pid = read().unwrap();
        s.stop();
        // gone, or a zombie its new parent has not collected yet (SIGKILL takes a moment)
        let stat = || std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let dead = || stat().is_empty() || stat().contains(") Z ");
        let until = Instant::now() + Duration::from_secs(2);
        while !dead() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(dead(), "still running: {}", stat());
    }

    #[test]
    fn a_process_that_cannot_be_waited_for_counts_as_ended() {
        let t = tempfile::tempdir().unwrap();
        let mut s = service(t.path(), "exit 0\n", false);
        s.tick();
        let pid = s.pid().unwrap() as i32;
        // reaped behind the supervisor's back: try_wait then fails with ECHILD
        assert_eq!(unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) }, pid);
        s.tick();
        assert!(s.pid().is_none());
    }

    #[test]
    fn no_restart_when_not_wanted() {
        let t = tempfile::tempdir().unwrap();
        let mut s = service(t.path(), "exit 3\n", false);
        s.tick();
        std::thread::sleep(Duration::from_millis(300));
        s.tick();
        assert!(s.pid().is_none() && s.next_start.is_none());
    }
}
