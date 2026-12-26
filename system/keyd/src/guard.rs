//! taunus-authd's own state. Nothing here reads a file the user's programs can write.
//!
//! In its directory (/data/keys/authd, root only):
//!   passcode    its copy of the passcode (format of taunus_core::passcode), changed only through
//!               the service: with the old code, or the first time when there is none
//!   fails       wrong codes in a row and until when no code is checked: "COUNT UNTIL" (survives
//!               restarts; rewritten in place, so a full /data cannot stop the counting; also kept
//!               in memory). UNTIL is wall clock; while the service runs, the delay also has to
//!               pass on the boot clock, which cannot be set
//!   rootdebug   debug builds: rooted debugging kept over a restart (the shell asks: Keep)
//!   imported    the passcode older systems kept in the user's config dir was taken over (once)
//! and the authorization tdtd --root reads (taunus_core::rootdebug, /run/taunus-rootdebug).
//!
//! The build type is `debug`: a debug build only skips checks (passcode, one computer, expiry, off
//! after restart).
use std::cell::Cell;
use std::io::{Seek, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use taunus_core::passcode;
use taunus_core::paths::write_atomic;
use taunus_core::rootdebug::{self, Auth};

/// Wrong codes in a row before the delays start.
pub const FREE_TRIES: u32 = 5;
/// The first delay (seconds); it doubles with every further wrong code, up to MAX_DELAY.
pub const FIRST_DELAY: u64 = 30;
pub const MAX_DELAY: u64 = 3600;

#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// the code was wrong
    Wrong,
    /// too many wrong codes: no code is checked for this many seconds
    Wait(u64),
    /// release: the passcode is shorter than rootdebug::MIN_PASSCODE
    Short,
    /// no passcode set through the service
    NoPasscode,
    Other(String),
}

impl Refusal {
    /// The answer line for the shell / Settings.
    pub fn reply(&self) -> String {
        match self {
            Refusal::Wrong => "wrong".into(),
            Refusal::Wait(s) => format!("wait {s}"),
            Refusal::Short => "short".into(),
            Refusal::NoPasscode => "nopasscode".into(),
            Refusal::Other(_) => "refused".into(),
        }
    }
}

pub fn other<T: ToString>(e: T) -> Refusal {
    Refusal::Other(e.to_string())
}

/// Seconds to wait after `count` wrong codes in a row.
pub fn delay(count: u32) -> u64 {
    if count < FREE_TRIES {
        return 0;
    }
    (FIRST_DELAY << (count - FREE_TRIES).min(16)).min(MAX_DELAY)
}

fn digits_ok(code: &str) -> bool {
    (passcode::MIN..=passcode::MAX).contains(&code.len())
        && code.bytes().all(|b| b.is_ascii_digit())
}

pub struct Guard {
    /// root only
    pub dir: PathBuf,
    /// the authorization for tdtd --root
    pub run: PathBuf,
    pub debug: bool,
    /// the wrong-code count as last known, in case the file cannot be written
    mem: Cell<(u32, u64)>,
    /// the end of the running delay on the boot clock
    hold: Cell<u64>,
    /// [`rootdebug::boot_now`], replaced by tests
    clock: fn() -> u64,
}

impl Guard {
    pub fn new(dir: PathBuf, run: PathBuf, debug: bool) -> Guard {
        Guard {
            dir,
            run,
            debug,
            mem: Cell::new((0, 0)),
            hold: Cell::new(0),
            clock: rootdebug::boot_now,
        }
    }

    fn fails(&self) -> (u32, u64) {
        let s = std::fs::read_to_string(self.dir.join("fails")).unwrap_or_default();
        let mut it = s.split_whitespace().map(|v| v.parse::<u64>().unwrap_or(0));
        let (n, until) = (it.next().unwrap_or(0) as u32, it.next().unwrap_or(0));
        let (mn, muntil) = self.mem.get();
        (n.max(mn), until.max(muntil))
    }

    /// Store the count. The file keeps its size and is written in place: no new inode or block is
    /// needed.
    fn set_fails(&self, count: u32, until: u64) -> std::io::Result<()> {
        self.mem.set((count, until));
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(self.dir.join("fails"))?;
        f.seek(std::io::SeekFrom::Start(0))?;
        f.write_all(format!("{count:>10} {until:>20}\n").as_bytes())?;
        f.sync_data()
    }

    /// Seconds until codes are checked again: the later of both clocks. A wall clock set forward
    /// does not end it, one set back cannot make it longer than MAX_DELAY.
    pub fn wait(&self, now: u64) -> u64 {
        let wall = self.fails().1.saturating_sub(now);
        wall.max(self.hold.get().saturating_sub((self.clock)())).min(MAX_DELAY)
    }

    /// One try of a code: `right` checks it, only when no delay runs. Wrong codes count, across
    /// restarts: the try is counted as wrong before the check (and refused when that cannot be
    /// stored), undone when it is right.
    pub fn attempt(&self, now: u64, right: impl FnOnce() -> bool) -> Result<(), Refusal> {
        let w = self.wait(now);
        if w > 0 {
            return Err(Refusal::Wait(w));
        }
        let (n, _) = self.fails();
        let n = n + 1;
        self.hold.set((self.clock)() + delay(n));
        self.set_fails(n, now + delay(n))
            .map_err(|e| other(format!("cannot count the try: {e}")))?;
        if right() {
            self.mem.set((0, 0));
            self.hold.set(0);
            if let Err(e) = self.set_fails(0, 0) {
                eprintln!("taunus-authd: fails: {e}");
            }
            return Ok(());
        }
        match self.wait(now) {
            0 => Err(Refusal::Wrong),
            w => Err(Refusal::Wait(w)),
        }
    }

    /// Older systems: take over the passcode the user's config dir had, once (later that copy never
    /// counts). Not marked as done while it fails: the next start tries again.
    pub fn import(&self, user_dir: &Path) {
        let done = self.dir.join("imported");
        if done.exists() {
            return;
        }
        if !self.has_passcode() {
            if let Err(e) = self.take_over(user_dir) {
                eprintln!("taunus-authd: passcode of older systems: {e}");
                return;
            }
        }
        if let Err(e) = write_atomic(&done, b"", Some(0o600)) {
            eprintln!("taunus-authd: {}: {e}", done.display());
        }
    }

    /// Copy the user's passcode record, when there is a usable one.
    fn take_over(&self, user_dir: &Path) -> std::io::Result<()> {
        use std::io::Read;
        let mut b = Vec::new();
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(passcode::file(user_dir));
        match opened {
            Ok(f) => f.take(4096).read_to_end(&mut b)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if passcode::valid(&b) {
            write_atomic(&passcode::file(&self.dir), &b, Some(0o600))?;
            eprintln!("taunus-authd: took over the passcode of older systems");
        }
        Ok(())
    }

    pub fn has_passcode(&self) -> bool {
        passcode::enabled_in(&self.dir)
    }

    /// The code against the service's own record.
    pub fn check(&self, code: &str, now: u64) -> Result<(), Refusal> {
        if !self.has_passcode() {
            return Err(Refusal::NoPasscode);
        }
        self.attempt(now, || passcode::check_in(&self.dir, code))
    }

    /// Set (`Some`) or remove (`None`) the passcode. When one is set, `old` has to be it.
    pub fn set_passcode(
        &self,
        old: Option<&str>,
        new: Option<&str>,
        now: u64,
    ) -> Result<(), Refusal> {
        if new.is_some_and(|n| !digits_ok(n)) {
            return Err(other("the passcode must be 4-32 digits"));
        }
        if self.has_passcode() {
            // no code given is no guess: not counted
            self.check(old.ok_or(Refusal::Wrong)?, now)?;
        }
        passcode::set_in(&self.dir, new).map_err(other)?;
        // release: rooted debugging needs the passcode
        if new.is_none() && !self.debug {
            self.off();
        }
        Ok(())
    }

    fn write_run(&self, a: &Auth) -> std::io::Result<()> {
        write_atomic(&self.run, a.render().as_bytes(), Some(0o644))?;
        // the service runs with umask 077; the shell and Settings read the state
        std::fs::set_permissions(&self.run, std::fs::Permissions::from_mode(0o644))
    }

    fn kept(&self) -> PathBuf {
        self.dir.join("rootdebug")
    }

    /// Turn rooted debugging on for `keys`. Release: one computer, the passcode (6+ digits), until
    /// LIFETIME is over. Debug: no code, any number of computers, kept over a restart. `now`: wall
    /// clock (the passcode delay), `boot`: [`rootdebug::boot_now`] (the expiry).
    pub fn on(
        &self,
        code: Option<&str>,
        keys: &[String],
        now: u64,
        boot: u64,
    ) -> Result<Auth, Refusal> {
        if keys.is_empty() || !keys.iter().all(|k| rootdebug::key_ok(k)) {
            return Err(other("bad computer key"));
        }
        let a = if self.debug {
            Auth { expires: 0, keys: keys.to_vec() }
        } else {
            if keys.len() != 1 {
                return Err(other("one computer only"));
            }
            if !self.has_passcode() {
                return Err(Refusal::NoPasscode);
            }
            if passcode::length_in(&self.dir).unwrap_or(0) < rootdebug::MIN_PASSCODE {
                return Err(Refusal::Short);
            }
            self.check(code.unwrap_or(""), now)?;
            Auth { expires: boot + rootdebug::LIFETIME, keys: keys.to_vec() }
        };
        self.write_run(&a).map_err(other)?;
        if self.debug {
            write_atomic(&self.kept(), a.render().as_bytes(), Some(0o600)).map_err(other)?;
        }
        Ok(a)
    }

    pub fn off(&self) {
        remove(&self.run);
        remove(&self.kept());
    }

    /// Debug: "Keep" after a restart.
    pub fn keep(&self) -> Result<Auth, Refusal> {
        if !self.debug {
            return Err(other("nothing is kept over a restart in release builds"));
        }
        let a =
            rootdebug::read_in(&self.kept()).ok_or_else(|| other("rooted debugging was not on"))?;
        self.write_run(&a).map_err(other)?;
        Ok(a)
    }

    /// "on", "pending" (debug: was on before the restart, waits for Keep) or "off".
    pub fn status(&self, boot: u64) -> &'static str {
        if rootdebug::read_in(&self.run).is_some_and(|a| a.valid_at(boot)) {
            "on"
        } else if self.debug && rootdebug::read_in(&self.kept()).is_some() {
            "pending"
        } else {
            "off"
        }
    }

    /// The service starts: a release build keeps nothing from before (a debug image may have run
    /// before it).
    pub fn start(&self) {
        // made now, while there is room: later it is only rewritten in place
        let (n, until) = self.fails();
        if let Err(e) = self.set_fails(n, until) {
            eprintln!("taunus-authd: fails: {e}");
        }
        if !self.debug {
            remove(&self.kept());
        }
    }

    /// True when rooted debugging was on and has run out now (then it is off: the caller stops tdtd
    /// --root).
    pub fn expire(&self, boot: u64) -> bool {
        match rootdebug::read_in(&self.run) {
            Some(a) if !a.valid_at(boot) => {
                self.off();
                true
            }
            _ => false,
        }
    }
}

/// Delete a file that may well not be there.
fn remove(p: &Path) {
    if let Err(e) = std::fs::remove_file(p) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!("taunus-authd: {}: {e}", p.display());
        }
    }
}

#[cfg(test)]
mod tests;
