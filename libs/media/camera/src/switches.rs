//! The camera cover and the microphone/camera switch, from taunus-hwd (the session cannot read
//! /dev/input).
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::path::Path;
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

/// The connection to taunus-hwd now in use; the viewfinder shuts it down to end the thread.
pub(crate) type Link = Arc<Mutex<Option<UnixStream>>>;

type Lines = BufReader<UnixStream>;

/// How soon a lost taunus-hwd is tried again.
const RETRY: Duration = Duration::from_millis(500);

fn take_line(sh: &Shared, line: &str) {
    if let Some(st) = State::parse(line) {
        apply(sh, |f| {
            f.cover = st.cover.unwrap_or(false);
            f.off = st.mute.unwrap_or(false);
        });
        return;
    }
    match Event::parse(line) {
        Some(Event::Cover(c)) => apply(sh, |f| f.cover = c),
        Some(Event::Mute(m)) => apply(sh, |f| f.off = m),
        _ => {}
    }
}

/// Connect and take where the switches are now; the connection is left in `link`. None also when
/// the viewfinder is stopping.
fn connect(socket: &Path, sh: &Shared, link: &Link) -> std::io::Result<Option<Lines>> {
    let s = UnixStream::connect(socket)?;
    s.set_read_timeout(Some(RETRY))?;
    let mut r = BufReader::new(s.try_clone()?);
    {
        // under the lock the viewfinder takes after setting `stop`: none is left open behind it
        let mut current = link.lock().unwrap();
        if sh.0.lock().unwrap().stop {
            return Ok(None);
        }
        *current = Some(s.try_clone()?);
    }
    let mut line = String::new();
    r.read_line(&mut line)?;
    take_line(sh, &line);
    s.set_read_timeout(None)?;
    Ok(Some(r))
}

/// Read where the switches are now, then follow them on a thread, which connects again when
/// taunus-hwd restarts. Without taunus-hwd (the PC) both count as open.
pub fn follow(sh: &Arc<Shared>, link: &Link) {
    follow_at(Path::new(SOCKET), sh, link)
}

fn follow_at(socket: &Path, sh: &Arc<Shared>, link: &Link) {
    let first = match connect(socket, sh, link) {
        Ok(r) => r,
        Err(e) if e.kind() == ErrorKind::NotFound => return,
        Err(e) => {
            eprintln!("taunus-camera: {}: {e}", socket.display());
            None
        }
    };
    let (socket, sh, link) = (socket.to_path_buf(), sh.clone(), link.clone());
    let thread = std::thread::Builder::new().name("camera-switches".into()).spawn(move || {
        let mut reader = first;
        while !sh.0.lock().unwrap().stop {
            match reader.take() {
                Some(r) => r.lines().map_while(Result::ok).for_each(|l| take_line(&sh, &l)),
                None => {
                    std::thread::sleep(RETRY);
                    reader = connect(&socket, &sh, &link).unwrap_or(None);
                }
            }
        }
    });
    if let Err(e) = thread {
        eprintln!("taunus-camera: switches thread: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    /// Waits (with a limit) until the switches read as `cover`.
    fn wait_cover(sh: &Shared, cover: bool) {
        let g = sh.0.lock().unwrap();
        let limit = Duration::from_secs(5);
        let (g, _) = sh.1.wait_timeout_while(g, limit, |f| f.cover != cover).unwrap();
        assert_eq!(g.cover, cover);
    }

    #[test]
    fn a_restarted_daemon_is_followed_again() {
        let path = std::env::temp_dir().join(format!("taunus-switches-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let daemon = std::thread::spawn(move || {
            for state in ["state cover=1", "state cover=0"] {
                let (mut s, _) = listener.accept().unwrap();
                writeln!(s, "{state}").unwrap();
            }
        });
        let (sh, link) = (Arc::<Shared>::default(), Link::default());
        follow_at(&path, &sh, &link);
        wait_cover(&sh, false);
        sh.0.lock().unwrap().stop = true;
        daemon.join().unwrap();
        std::fs::remove_file(&path).unwrap();
    }
}
