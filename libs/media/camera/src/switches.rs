//! The camera cover and the microphone/camera switch, from taunus-hwd (the session cannot read
//! /dev/input).
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use taunus_system::hwd::{Event, State, SOCKET};

/// What the camera thread is told: by the switches, and by the Viewfinder to stop.
#[derive(Default)]
pub(crate) struct Flags {
    pub(crate) stop: bool,
    pub(crate) cover: bool,
    pub(crate) off: bool,
}
pub(crate) type Shared = (Mutex<Flags>, Condvar);

fn apply(sh: &Shared, f: impl FnOnce(&mut Flags)) {
    let mut g = sh.0.lock().unwrap();
    f(&mut g);
    sh.1.notify_all();
}

/// Read where the switches are now, then follow them on a thread. Without taunus-hwd (the PC) both
/// count as open. Returns the connection so dropping the viewfinder can end the thread.
pub fn follow(sh: &Arc<Shared>) -> Option<UnixStream> {
    let s = match UnixStream::connect(SOCKET) {
        Ok(s) => s,
        Err(e) => {
            if e.kind() != ErrorKind::NotFound {
                eprintln!("taunus-camera: {SOCKET}: {e}");
            }
            return None;
        }
    };
    let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
    let reader = s.try_clone().map_err(|e| eprintln!("taunus-camera: {SOCKET}: {e}")).ok()?;
    let mut r = BufReader::new(reader);
    let mut line = String::new();
    match r.read_line(&mut line) {
        Ok(_) => match State::parse(&line) {
            Some(st) => apply(sh, |f| {
                f.cover = st.cover.unwrap_or(false);
                f.off = st.mute.unwrap_or(false);
            }),
            None => eprintln!("taunus-camera: {SOCKET}: no switch state"),
        },
        Err(e) => eprintln!("taunus-camera: {SOCKET}: {e}"),
    }
    let _ = s.set_read_timeout(None);
    let sh = sh.clone();
    let thread = std::thread::Builder::new().name("camera-switches".into()).spawn(move || {
        for line in r.lines().map_while(Result::ok) {
            match Event::parse(&line) {
                Some(Event::Cover(c)) => apply(&sh, |f| f.cover = c),
                Some(Event::Mute(m)) => apply(&sh, |f| f.off = m),
                _ => {}
            }
        }
    });
    if let Err(e) = thread {
        eprintln!("taunus-camera: switches thread: {e}");
    }
    Some(s)
}
