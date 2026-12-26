//! One receiver program: started while wanted, started again (after a pause) when it ends, stopped
//! when not wanted.
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// before it is started again after it ended by itself (no network yet, PipeWire restarting)
const RETRY: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Speaker {
    child: Option<Child>,
    ended: Option<Instant>,
}

impl Speaker {
    #[cfg(test)]
    fn running(&self) -> bool {
        self.child.is_some()
    }

    /// Call regularly. True when it was just stopped because it is no longer wanted.
    pub fn keep(&mut self, wanted: bool, command: impl FnOnce() -> Command) -> bool {
        let ended = self.child.as_mut().and_then(|c| {
            c.try_wait().unwrap_or_else(|e| {
                eprintln!("taunus-castd: wait: {e}");
                None
            })
        });
        if let Some(status) = ended {
            eprintln!("taunus-castd: ended: {status}");
            self.child = None;
            self.ended = Some(Instant::now());
        }
        if !wanted {
            // switched off and on again: no pause
            self.ended = None;
            return self.stop();
        }
        if self.child.is_none() && self.ended.is_none_or(|at| at.elapsed() >= RETRY) {
            let mut c = command();
            // it goes when this service goes, however that happens
            unsafe {
                c.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
            match c.spawn() {
                Ok(child) => self.child = Some(child),
                Err(e) => {
                    eprintln!("taunus-castd: {:?}: {e}", c.get_program());
                    self.ended = Some(Instant::now());
                }
            }
        }
        false
    }

    fn stop(&mut self) -> bool {
        let Some(mut child) = self.child.take() else { return false };
        let _ = child.kill();
        let _ = child.wait();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sleeper() -> Command {
        let mut c = Command::new("sleep");
        c.arg("30");
        c
    }

    #[test]
    fn runs_only_while_wanted() {
        let mut s = Speaker::default();
        assert!(!s.keep(false, sleeper));
        assert!(!s.running());
        s.keep(true, sleeper);
        assert!(s.running());
        assert!(s.keep(false, sleeper), "stopped");
        assert!(!s.running());
        s.keep(true, sleeper);
        assert!(s.running(), "on again at once");
        s.keep(false, sleeper);
    }

    #[test]
    fn waits_before_starting_again() {
        let mut s = Speaker::default();
        s.keep(true, || Command::new("true"));
        s.child.as_mut().unwrap().wait().unwrap();
        s.keep(true, || panic!("too soon"));
        assert!(!s.running());
    }
}
