//! taunus-authd's own state. Nothing here reads a file the user's programs can write.
//!
//! In its directory (/data/keys/authd, root only):
//!   passcode    its copy of the passcode (format of taunus_core::passcode), changed only through the service:
//!               with the old code, or the first time when there is none
//!   fails       wrong codes in a row and until when no code is checked: "COUNT UNTIL" (survives restarts;
//!               rewritten in place, so a full /data cannot stop the counting; also kept in memory). UNTIL is wall
//!               clock; while the service runs, the delay also has to pass on the boot clock, which cannot be set
//!   rootdebug   debug builds: rooted debugging kept over a restart (the shell asks: Keep)
//!   imported    the passcode older systems kept in the user's config dir was taken over (once)
//! and the authorization tdtd --root reads (taunus_core::rootdebug, /run/taunus-rootdebug).
//!
//! The build type is `debug`: a debug build only skips checks (passcode, one computer, expiry, off after restart).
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

    /// Store the count. The file keeps its size and is written in place: no new inode or block is needed.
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

    /// Seconds until codes are checked again: the later of both clocks. A wall clock set forward does not end it,
    /// one set back cannot make it longer than MAX_DELAY.
    pub fn wait(&self, now: u64) -> u64 {
        let wall = self.fails().1.saturating_sub(now);
        wall.max(self.hold.get().saturating_sub((self.clock)())).min(MAX_DELAY)
    }

    /// One try of a code: `right` checks it, only when no delay runs. Wrong codes count, across restarts: the try
    /// is counted as wrong before the check (and refused when that cannot be stored), undone when it is right.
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

    /// Older systems: take over the passcode the user's config dir had, once (later that copy never counts).
    pub fn import(&self, user_dir: &Path) {
        let done = self.dir.join("imported");
        if done.exists() {
            return;
        }
        if !self.has_passcode() {
            let mut b = Vec::new();
            let read = std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(passcode::file(user_dir))
                .and_then(|mut f| {
                    use std::io::Read;
                    std::io::Read::by_ref(&mut f).take(4096).read_to_end(&mut b)
                });
            if read.is_ok() && passcode::valid(&b) {
                match write_atomic(&passcode::file(&self.dir), &b, Some(0o600)) {
                    Ok(()) => eprintln!("taunus-authd: took over the passcode of older systems"),
                    Err(e) => eprintln!("taunus-authd: passcode: {e}"),
                }
            }
        }
        let _ = write_atomic(&done, b"", Some(0o600));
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

    /// Turn rooted debugging on for `keys`. Release: one computer, the passcode (6+ digits), until LIFETIME is over.
    /// Debug: no code, any number of computers, kept over a restart. `now`: wall clock (the passcode delay),
    /// `boot`: [`rootdebug::boot_now`] (the expiry).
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
        for p in [self.run.clone(), self.kept()] {
            if let Err(e) = std::fs::remove_file(&p) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("taunus-authd: {}: {e}", p.display());
                }
            }
        }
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

    /// The service starts: a release build keeps nothing from before (a debug image may have run before it).
    pub fn start(&self) {
        // made now, while there is room: later it is only rewritten in place
        let (n, until) = self.fails();
        if let Err(e) = self.set_fails(n, until) {
            eprintln!("taunus-authd: fails: {e}");
        }
        if !self.debug {
            let _ = std::fs::remove_file(self.kept());
        }
    }

    /// True when rooted debugging was on and has run out now (then it is off: the caller stops tdtd --root).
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

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(debug: bool) -> (tempfile::TempDir, Guard) {
        let d = tempfile::tempdir().unwrap();
        let g = Guard::new(d.path().join("authd"), d.path().join("run-rootdebug"), debug);
        std::fs::create_dir_all(&g.dir).unwrap();
        (d, g)
    }

    fn key(b: u8) -> String {
        hex::encode([b; 32])
    }

    fn mode(p: &std::path::Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn passcode_first_set_then_only_with_the_old_one() {
        let (_d, g) = guard(false);
        assert!(!g.has_passcode());
        assert_eq!(g.check("123456", 100), Err(Refusal::NoPasscode));
        // first time: no old code needed
        g.set_passcode(None, Some("123456"), 100).unwrap();
        assert!(g.has_passcode());
        assert_eq!(mode(&passcode::file(&g.dir)), 0o600);
        // change: without or with a wrong old code refused, with the right one done
        assert_eq!(g.set_passcode(None, Some("654321"), 100), Err(Refusal::Wrong));
        assert_eq!(g.set_passcode(Some("111111"), Some("654321"), 100), Err(Refusal::Wrong));
        g.set_passcode(Some("123456"), Some("654321"), 100).unwrap();
        assert!(g.check("654321", 100).is_ok());
        assert_eq!(g.check("123456", 100), Err(Refusal::Wrong));
        // bad new codes are refused before anything is checked
        assert!(matches!(
            g.set_passcode(Some("654321"), Some("12a4"), 100),
            Err(Refusal::Other(_))
        ));
        assert!(matches!(g.set_passcode(Some("654321"), Some("123"), 100), Err(Refusal::Other(_))));
        // remove (with the code), then a first set is possible again
        g.set_passcode(Some("654321"), None, 100).unwrap();
        assert!(!g.has_passcode());
        g.set_passcode(None, Some("2580"), 100).unwrap();
    }

    #[test]
    fn setting_the_clock_forward_does_not_end_a_delay() {
        thread_local!(static BOOT: Cell<u64> = const { Cell::new(50) });
        let (_d, mut g) = guard(false);
        g.clock = || BOOT.get();
        g.set_passcode(None, Some("123456"), 0).unwrap();
        for _ in 0..5 {
            let _ = g.check("000000", 1000);
        }
        assert_eq!(g.check("123456", 1_000_000), Err(Refusal::Wait(30)));
        BOOT.set(70);
        assert_eq!(g.wait(1_000_000), 10);
        BOOT.set(80);
        assert!(g.check("123456", 1_000_000).is_ok());
    }

    #[test]
    fn delays_grow_and_survive_a_restart() {
        assert_eq!((0..5).map(delay).collect::<Vec<_>>(), vec![0; 5]);
        assert_eq!((delay(5), delay(6), delay(7), delay(40)), (30, 60, 120, MAX_DELAY));
        let (_d, g) = guard(false);
        g.set_passcode(None, Some("123456"), 0).unwrap();
        for _ in 0..4 {
            assert_eq!(g.check("000000", 1000), Err(Refusal::Wrong));
        }
        assert_eq!(g.wait(1000), 0);
        // the fifth: the delay starts and is the answer
        assert_eq!(g.check("000000", 1000), Err(Refusal::Wait(30)));
        // the right code is not even checked while the delay runs, also by a new instance (service restart)
        let g2 = Guard::new(g.dir.clone(), g.run.clone(), false);
        assert_eq!(g2.check("123456", 1010), Err(Refusal::Wait(20)));
        assert_eq!(g2.check("000000", 1030), Err(Refusal::Wait(60)));
        assert_eq!(g2.wait(1030), 60);
        // a clock set back does not make it longer than the longest delay
        g2.set_fails(6, 1090 + 10 * MAX_DELAY).unwrap();
        assert_eq!(g2.wait(1090), MAX_DELAY);
        let g2 = Guard::new(g.dir.clone(), g.run.clone(), false);
        g2.set_fails(6, 1090).unwrap();
        // the right code ends it
        assert!(g2.check("123456", 1090).is_ok());
        assert_eq!(g2.wait(1090), 0);
        assert_eq!(g2.fails(), (0, 0));
        assert_eq!(g2.check("000000", 1090), Err(Refusal::Wrong));
        assert_eq!(g2.wait(1090), 0);
    }

    #[test]
    fn counting_survives_a_file_that_cannot_be_written() {
        let (_d, g) = guard(false);
        g.set_passcode(None, Some("123456"), 0).unwrap();
        g.start();
        let size = std::fs::metadata(g.dir.join("fails")).unwrap().len();
        // the file cannot be written (a directory in its place): no code is checked at all
        std::fs::remove_file(g.dir.join("fails")).unwrap();
        std::fs::create_dir(g.dir.join("fails")).unwrap();
        assert!(matches!(g.check("123456", 100), Err(Refusal::Other(_))));
        std::fs::remove_dir(g.dir.join("fails")).unwrap();
        // what was counted in memory still counts (the refused try was one)
        for _ in 0..3 {
            assert_eq!(g.check("000000", 100), Err(Refusal::Wrong));
        }
        std::fs::remove_file(g.dir.join("fails")).unwrap();
        assert_eq!(g.check("000000", 100), Err(Refusal::Wait(30)));
        assert_eq!(std::fs::metadata(g.dir.join("fails")).unwrap().len(), size);
    }

    #[test]
    fn the_old_passcode_is_imported_once() {
        let (d, g) = guard(false);
        // the user's old copy is taken over once
        let user = d.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        passcode::set_in(&user, Some("2580")).unwrap();
        g.import(&user);
        assert!(g.check("2580", 0).is_ok());
        g.set_passcode(Some("2580"), None, 0).unwrap();
        g.import(&user);
        assert!(!g.has_passcode());
    }

    #[test]
    fn release_one_computer_passcode_expiry_nothing_kept() {
        let (_d, g) = guard(false);
        let (k1, k2) = (key(1), key(2));
        assert_eq!(g.on(None, &[k1.clone()], 100, 100), Err(Refusal::NoPasscode));
        g.set_passcode(None, Some("1234"), 100).unwrap();
        assert_eq!(g.on(Some("1234"), &[k1.clone()], 100, 100), Err(Refusal::Short));
        g.set_passcode(Some("1234"), Some("123456"), 100).unwrap();
        assert!(matches!(
            g.on(Some("123456"), &[k1.clone(), k2.clone()], 100, 100),
            Err(Refusal::Other(_))
        ));
        assert!(matches!(
            g.on(Some("123456"), &["AB".repeat(32)], 100, 100),
            Err(Refusal::Other(_))
        ));
        assert_eq!(g.on(None, &[k1.clone()], 100, 100), Err(Refusal::Wrong));
        assert_eq!(g.on(Some("654321"), &[k1.clone()], 100, 100), Err(Refusal::Wrong));
        assert!(!g.run.exists());
        let a = g.on(Some("123456"), &[k1.clone()], 100, 100).unwrap();
        assert_eq!(a, Auth { expires: 100 + rootdebug::LIFETIME, keys: vec![k1.clone()] });
        assert_eq!(rootdebug::read_in(&g.run), Some(a));
        assert_eq!(mode(&g.run), 0o644);
        assert!(!g.kept().exists());
        assert_eq!(g.status(100), "on");
        // no Keep in release, and a restart forgets
        assert!(g.keep().is_err());
        assert!(!g.expire(100 + rootdebug::LIFETIME - 1));
        assert!(g.expire(100 + rootdebug::LIFETIME));
        assert!(!g.run.exists());
        assert_eq!(g.status(100), "off");
        // removing the passcode turns it off
        g.on(Some("123456"), &[k2], 200, 200).unwrap();
        g.set_passcode(Some("123456"), None, 200).unwrap();
        assert!(!g.run.exists());
        // a kept file from a debug image is dropped
        std::fs::write(g.kept(), Auth { expires: 0, keys: vec![k1] }.render()).unwrap();
        assert_eq!(g.status(300), "off");
        g.start();
        assert!(!g.kept().exists());
    }

    #[test]
    fn debug_confirm_only_any_computers_keep_after_restart() {
        let (_d, g) = guard(true);
        let keys = vec![key(1), key(2)];
        // no passcode, no code
        let a = g.on(None, &keys, 100, 100).unwrap();
        assert_eq!(a, Auth { expires: 0, keys: keys.clone() });
        assert_eq!(rootdebug::read_in(&g.run), Some(a.clone()));
        assert_eq!(mode(&g.kept()), 0o600);
        assert!(!g.expire(u64::MAX - 1));
        // restart: /run is empty, the kept copy waits for Keep
        std::fs::remove_file(&g.run).unwrap();
        g.start();
        assert_eq!(g.status(100), "pending");
        assert_eq!(g.keep().unwrap(), a);
        assert_eq!(g.status(100), "on");
        // Disable
        g.off();
        assert_eq!(g.status(100), "off");
        assert!(g.keep().is_err());
        assert!(g.on(None, &[], 100, 100).is_err());
        // removing the passcode leaves it alone in debug builds
        g.on(None, &keys, 100, 100).unwrap();
        g.set_passcode(None, Some("1234"), 100).unwrap();
        g.set_passcode(Some("1234"), None, 100).unwrap();
        assert_eq!(g.status(100), "on");
    }
}
