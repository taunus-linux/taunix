//! App lifecycle on Taunus: the shell ends apps that have been in the background for a while
//! (SIGTERM, SIGKILL [`GRACE`] later) and keeps them in Recents; tapping one there starts it
//! again with `TAUNUS_RESTORE=1`. When the voice assistant opens it ends every app and kills what
//! is left after [`ASSISTANT_GRACE`] (500 ms): saving must be quick. Native apps therefore
//!
//! * keep what matters on disk as they go (they can be killed at any time), and
//! * on SIGTERM save their state and exit ([`on_terminate`]);
//! * when started with `TAUNUS_RESTORE=1` ([`restoring`]), come back as they were ([`load_state`]).
use std::path::PathBuf;
use std::time::Duration;

/// Env var set by the shell when it starts an app again from Recents.
pub const RESTORE_ENV: &str = "TAUNUS_RESTORE";
/// What the shell waits for an app to exit after SIGTERM before it sends SIGKILL.
pub const GRACE: Duration = Duration::from_secs(3);
/// The same when the voice assistant opens (it needs the memory for its models at once).
pub const ASSISTANT_GRACE: Duration = Duration::from_millis(500);

/// Started again from Recents: restore the saved state.
pub fn restoring() -> bool {
    std::env::var_os(RESTORE_ENV).is_some_and(|v| v == "1")
}

/// ~/.local/state/taunus/<app>.json
pub fn state_file(app: &str) -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into()))
            .join(".local/state")
    });
    base.join("taunus").join(format!("{app}.json"))
}

pub fn save_state(app: &str, v: &serde_json::Value) {
    let p = state_file(app);
    if let Err(e) = crate::paths::write_atomic(&p, v.to_string().as_bytes(), Some(0o600)) {
        eprintln!("{app}: saving state: {e}");
    }
}

/// The saved state; None when there is none, or (logged) when it cannot be read.
pub fn load_state(app: &str) -> Option<serde_json::Value> {
    read_state(&state_file(app)).unwrap_or_else(|e| {
        eprintln!("{app}: loading state: {e}");
        None
    })
}

fn read_state(path: &std::path::Path) -> Result<Option<serde_json::Value>, String> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|e| e.to_string())
}

/// The saved state as `T` (a struct with `#[derive(Serialize, Deserialize)]`); None when there is
/// none or it does not fit any more (after an update).
pub fn load<T: serde::de::DeserializeOwned>(app: &str) -> Option<T> {
    serde_json::from_value(load_state(app)?)
        .map_err(|e| eprintln!("{app}: loading state: {e}"))
        .ok()
}

pub fn save<T: serde::Serialize>(app: &str, state: &T) {
    match serde_json::to_value(state) {
        Ok(v) => save_state(app, &v),
        Err(e) => eprintln!("{app}: saving state: {e}"),
    }
}

/// Block SIGTERM and SIGINT in this thread and every thread it starts later; they wait for
/// [`on_terminate`]. For programs that start threads before they can install the handler: call
/// first thing in `main`.
pub fn block_terminate() -> libc::sigset_t {
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    }
}

/// Run `f` once SIGTERM (or SIGINT) arrives, then exit. `f` runs on a helper thread: hand it to the
/// UI thread (e.g. `slint::invoke_from_event_loop`) and call `exit` from there when saved. If that
/// does not happen within [`GRACE`] the process exits anyway.
///
/// Call at the very start of `main`, before any other thread exists: the signals are blocked
/// (inherited by every later thread) and taken with sigwait on the helper thread.
pub fn on_terminate(f: impl FnOnce() + Send + 'static) {
    unsafe {
        let set = SigSet(block_terminate());
        std::thread::spawn(move || {
            let set = set;
            let mut sig = 0;
            libc::sigwait(&set.0, &mut sig);
            std::thread::spawn(|| {
                std::thread::sleep(GRACE - Duration::from_millis(500));
                exit();
            });
            f();
        });
    }
}

struct SigSet(libc::sigset_t);
unsafe impl Send for SigSet {}

fn busy_dir() -> PathBuf {
    crate::paths::runtime_dir().join("taunus-busy")
}

/// While held, the shell does not end this app (or the one that started this process) for being out
/// of sight: for work that must not be cut off, and for a window another app waits for. Not for
/// ordinary background use.
pub struct Busy(PathBuf);

pub fn busy() -> Busy {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = busy_dir().join(format!("{}-{n}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(busy_dir()).and_then(|()| std::fs::write(&p, "")) {
        eprintln!("busy: {e}");
    }
    Busy(p)
}

impl Drop for Busy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The processes holding a [`Busy`] (some may be gone already).
pub fn busy_pids() -> Vec<i32> {
    let Ok(d) = std::fs::read_dir(busy_dir()) else { return Vec::new() };
    d.flatten().filter_map(|e| e.file_name().to_str()?.split('-').next()?.parse().ok()).collect()
}

/// Exit right away (children with PR_SET_PDEATHSIG go along).
pub fn exit() -> ! {
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_broken_state_file_is_an_error_and_a_missing_one_is_not() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        assert_eq!(super::read_state(&p), Ok(None));
        std::fs::write(&p, "{").unwrap();
        assert!(super::read_state(&p).is_err());
    }

    #[test]
    fn state_round_trip() {
        let d = tempfile::tempdir().unwrap();
        std::env::set_var("XDG_STATE_HOME", d.path());
        super::save_state("t", &serde_json::json!({ "page": 3 }));
        assert_eq!(super::load_state("t").unwrap()["page"], 3);
        assert!(super::state_file("t").starts_with(d.path()));
        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct S {
            page: i32,
        }
        super::save("typed", &S { page: 4 });
        assert_eq!(super::load::<S>("typed"), Some(S { page: 4 }));
        assert_eq!(super::load::<S>("t"), Some(S { page: 3 }));
    }
}
