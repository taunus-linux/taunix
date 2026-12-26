//! The passcode window of taunus-authd: `taunus-pinpad`, started here as its own user. It is what
//! makes the passcode the auth daemon's alone: no program of the session (Settings included) can
//! set or change it, they can only ask for this window. Its input is the touchscreen and the
//! keyboards/remotes of the device, opened and grabbed (EVIOCGRAB) here, as root, and handed over:
//! nobody else gets their events, and the kernel drops events another client writes into a grabbed
//! device. The window talks to authd over a socket pair; authd alone checks codes.
mod input;

use input::{devices, take};
pub use input::{has_key, pick, Dev};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The longest line taken from the window.
const MAX_LINE: u64 = 4096;
/// How long the window may stay open.
const LIFETIME: Duration = Duration::from_secs(300);
/// How long the window has to finish a line it started.
const LINE_TIME: Duration = Duration::from_secs(2);
pub struct Conf {
    pub program: PathBuf,
    /// the user the window runs as
    pub user: String,
    /// the session's Wayland socket
    pub wayland: PathBuf,
    /// where the window's runtime directory is made (private to its user)
    pub runtime: PathBuf,
    /// the session's config (language, text size: world readable)
    pub config: PathBuf,
}

impl Default for Conf {
    fn default() -> Conf {
        Conf {
            program: "/usr/local/sbin/taunus-pinpad".into(),
            user: "taunus-pin".into(),
            wayland: "/run/user/1000/wayland-0".into(),
            runtime: "/run/taunus-pinpad".into(),
            config: "/home/pad/.config".into(),
        }
    }
}

pub struct Window {
    child: Child,
    sock: BufReader<UnixStream>,
    /// the phone's keys, one word a line, for a window that has no keys of its own
    feed: UnixStream,
    since: Instant,
}

/// What a closed window left behind.
#[derive(Debug, PartialEq)]
pub enum Closed {
    /// the passcode was set, changed or removed
    Changed,
    Unchanged,
}

fn ids(user: &str) -> Option<(u32, u32)> {
    let name = std::ffi::CString::new(user).ok()?;
    let p = unsafe { libc::getpwnam(name.as_ptr()) };
    (!p.is_null()).then(|| unsafe { ((*p).pw_uid, (*p).pw_gid) })
}

/// The window's runtime directory, private to its user.
fn prepare_runtime(dir: &Path, uid: u32, gid: u32) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    std::os::unix::fs::chown(dir, Some(uid), Some(gid))
}

fn keep(fd: RawFd) {
    // the descriptor survives exec
    unsafe { libc::fcntl(fd, libc::F_SETFD, 0) };
}

impl Window {
    /// Start the window for `kind` ("on", "change" or "off").
    pub fn open(
        c: &Conf,
        kind: &str,
        touch_name: Option<&str>,
        hwd: &[&str],
    ) -> Result<Window, String> {
        let (uid, gid) = ids(&c.user).ok_or_else(|| format!("no user {}", c.user))?;
        let devs = devices();
        let (screen, keys) = pick(&devs, touch_name, hwd);
        // the touchscreen has to be ours: without it the window could be driven by someone else's
        // input
        let screen = match (touch_name, screen) {
            (Some(_), None) => return Err("the touchscreen is not there".into()),
            (_, Some(d)) => Some(take(d, true)?),
            _ => None,
        };
        let keys: Vec<File> = keys
            .into_iter()
            .filter_map(|d| take(d, false).map_err(|e| eprintln!("taunus-authd: pinpad: {e}")).ok())
            .collect();
        if let Err(e) = prepare_runtime(&c.runtime, uid, gid) {
            eprintln!("taunus-authd: pinpad: {}: {e}", c.runtime.display());
        }
        let wayland =
            UnixStream::connect(&c.wayland).map_err(|e| format!("{}: {e}", c.wayland.display()))?;
        let (mine, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
        let (feed, feed_in) = UnixStream::pair().map_err(|e| e.to_string())?;
        // handed over as they are: numbers the window is told
        let handed: Vec<RawFd> = [theirs.as_raw_fd(), feed_in.as_raw_fd()]
            .into_iter()
            .chain(screen.iter().chain(keys.iter()).map(AsRawFd::as_raw_fd))
            .collect();
        let (link, feed_fd, touch_fd) = (handed[0], handed[1], screen.as_ref().map(|_| handed[2]));
        let key_fds: Vec<String> =
            handed[2 + screen.iter().count()..].iter().map(|f| f.to_string()).collect();
        let mut cmd = Command::new(&c.program);
        cmd.args(["--kind", kind, "--link", &link.to_string(), "--feed", &feed_fd.to_string()]);
        if let Some(t) = touch_fd {
            cmd.args(["--touch", &t.to_string()]);
        }
        cmd.args(["--keys", &key_fds.join(",")])
            .env_clear()
            .env("WAYLAND_SOCKET", wayland.as_raw_fd().to_string())
            .env("XDG_RUNTIME_DIR", &c.runtime)
            .env("XDG_CONFIG_HOME", &c.config)
            .env("HOME", &c.runtime)
            .env("MESA_SHADER_CACHE_DISABLE", "1")
            .stdin(Stdio::null())
            .current_dir("/");
        let all: Vec<RawFd> = handed.iter().copied().chain([wayland.as_raw_fd()]).collect();
        unsafe {
            cmd.pre_exec(move || {
                all.iter().for_each(|f| keep(*f));
                // no group of root's stays, and the user's own are none
                if libc::setgroups(0, std::ptr::null()) != 0
                    || libc::setgid(gid) != 0
                    || libc::setuid(uid) != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn().map_err(|e| format!("{}: {e}", c.program.display()))?;
        // the window's copies are the only ones left: when it ends, the grabs end
        drop((screen, keys, theirs, feed_in, wayland));
        Ok(Window { child, sock: BufReader::new(mine), feed, since: Instant::now() })
    }

    pub fn fd(&self) -> RawFd {
        self.sock.get_ref().as_raw_fd()
    }

    /// Press a key of the phone's (a digit, `back` or `ok`). False: it did not arrive.
    pub fn key(&mut self, key: &str) -> bool {
        self.feed.set_write_timeout(Some(Duration::from_millis(500))).ok();
        writeln!(self.feed, "{key}").is_ok()
    }

    pub fn expired(&self) -> bool {
        self.since.elapsed() > LIFETIME
    }

    pub fn left(&self) -> Duration {
        LIFETIME.saturating_sub(self.since.elapsed())
    }

    /// The next request line; None when the window has closed the line, sent one that is too
    /// long, or not finished it in time (authd waits here: a slow window must not stall it).
    pub fn line(&mut self) -> Option<String> {
        let deadline = Instant::now() + LINE_TIME;
        let mut line = Vec::new();
        loop {
            let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
            self.sock.get_ref().set_read_timeout(Some(left)).ok()?;
            let buf = self.sock.fill_buf().ok().filter(|b| !b.is_empty())?;
            let end = buf.iter().position(|&b| b == b'\n');
            let n = end.map_or(buf.len(), |i| i + 1);
            line.extend_from_slice(&buf[..n]);
            self.sock.consume(n);
            if line.len() as u64 > MAX_LINE {
                return None;
            }
            if end.is_some() {
                return String::from_utf8(line).ok().map(|l| l.trim().to_string());
            }
        }
    }

    pub fn reply(&mut self, text: &str) {
        self.sock.get_ref().set_write_timeout(Some(Duration::from_secs(2))).ok();
        let _ = writeln!(self.sock.get_mut(), "{text}");
    }

    /// End it (the window is closed, or too slow): what it achieved.
    pub fn close(mut self) -> Closed {
        let _ = self.child.kill();
        match self.child.wait() {
            Ok(s) if s.success() => Closed::Changed,
            _ => Closed::Unchanged,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window() -> (Window, UnixStream) {
        let (mine, theirs) = UnixStream::pair().unwrap();
        let (feed, _) = UnixStream::pair().unwrap();
        let child = Command::new("true").spawn().unwrap();
        (Window { child, sock: BufReader::new(mine), feed, since: Instant::now() }, theirs)
    }

    #[test]
    fn a_line_from_the_window_has_a_limit() {
        let (mut w, mut theirs) = window();
        theirs.write_all(b"status\n").unwrap();
        assert_eq!(w.line().as_deref(), Some("status"));
        theirs.write_all(&[b'x'; MAX_LINE as usize + 1]).unwrap();
        theirs.write_all(b"\n").unwrap();
        assert_eq!(w.line(), None);
        w.close();
    }

    #[test]
    fn a_dripping_line_runs_out_of_time() {
        let (mut w, mut theirs) = window();
        let drip = std::thread::spawn(move || {
            while theirs.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        let start = Instant::now();
        assert_eq!(w.line(), None);
        assert!(start.elapsed() < LINE_TIME * 2);
        w.close();
        drip.join().unwrap();
    }
}
