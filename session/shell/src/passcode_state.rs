//! What the shell knows about the device passcode. Only taunus-authd has it; this keeps its last
//! answer, so frequent questions (per frame for the app lock) do not each go to the service.
use std::cell::Cell;
use std::time::{Duration, Instant};
use taunus_core::authd::{self, Status};

/// Asked again after this long.
const FRESH: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Known {
    last: Cell<Option<(Instant, Status)>>,
}

impl Known {
    /// The status, or None while the service never answered. On a failed request the last answer
    /// stays.
    pub fn get(&self) -> Option<Status> {
        if let Some((at, st)) = self.last.get() {
            if at.elapsed() < FRESH {
                return Some(st);
            }
        }
        match authd::status() {
            Ok(st) => {
                self.last.set(Some((Instant::now(), st)));
                Some(st)
            }
            Err(e) => {
                eprintln!("taunus-shell: auth service: {e}");
                self.last.get().map(|(_, st)| st)
            }
        }
    }

    /// The passcode may have changed: ask next time.
    pub fn forget(&self) {
        if let Some((_, st)) = self.last.get() {
            self.last.set(Some((Instant::now() - FRESH, st)));
        }
    }

    /// Known to have no passcode. Unknown counts as having one: locks stay locked while the service
    /// is away.
    pub fn none(&self) -> bool {
        matches!(self.get(), Some(Status::None))
    }

    /// Digits of the passcode (the keypads submit by themselves), or the shortest possible when
    /// unknown.
    pub fn length(&self) -> usize {
        self.get().and_then(|s| s.length()).filter(|n| *n > 0).unwrap_or(taunus_core::passcode::MIN)
    }

    /// Digits of the passcode, 0 when there is none or it is unknown.
    pub fn digits(&self) -> usize {
        self.get().and_then(|s| s.length()).unwrap_or(0)
    }
}
