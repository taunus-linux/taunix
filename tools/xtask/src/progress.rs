//! The progress screen on the device during `sync` (taunus-shell, `--sync`). Only for show: a shell that cannot
//! answer (not running, older than this) is ignored.
use crate::device::tdt;
use crate::run;
use std::time::Duration;

pub struct Screen {
    finished: bool,
}

fn tell(arg: &str) -> bool {
    run::quiet(tdt().args(["ui", "--sync", arg]))
}

impl Screen {
    pub fn start() -> Screen {
        tell("0");
        Screen { finished: false }
    }

    pub fn set(&self, percent: u32) {
        tell(&percent.to_string());
    }

    /// Full bar, then gone. `restarted`: the shell was replaced, so wait for the new one.
    pub fn done(mut self, restarted: bool) {
        self.finished = true;
        if restarted {
            std::thread::sleep(Duration::from_millis(1500));
        }
        for _ in 0..if restarted { 20 } else { 1 } {
            if tell("done") {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

/// A sync that failed does not leave the screen up.
impl Drop for Screen {
    fn drop(&mut self) {
        if !self.finished {
            tell("off");
        }
    }
}
