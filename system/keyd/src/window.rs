//! The passcode window of taunus-authd: `taunus-pinpad`, started here as its own user. It is what makes the passcode
//! the auth daemon's alone: no program of the session (Settings included) can set or change it, they can only ask
//! for this window. Its input is the touchscreen and the keyboards/remotes of the device, opened and grabbed
//! (EVIOCGRAB) here, as root, and handed over: nobody else gets their events, and the kernel drops events another
//! client writes into a grabbed device. The window talks to authd over a socket pair; authd alone checks codes.
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long the window may stay open.
const LIFETIME: Duration = Duration::from_secs(300);
const KEY_1: u16 = 2;
const KEY_ENTER: u16 = 28;
const KEY_KPENTER: u16 = 96;
const KEY_OK: u16 = 352;
const BTN_TOUCH: usize = 0x14a;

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

/// An input device as /sys shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Dev {
    pub path: PathBuf,
    pub name: String,
    /// capabilities/key: hex words, the highest first
    pub keys: String,
}

/// Does the key bitmap have key `code`?
pub fn has_key(caps: &str, code: u16) -> bool {
    let words: Vec<u64> =
        caps.split_whitespace().filter_map(|w| u64::from_str_radix(w, 16).ok()).collect();
    let (word, bit) = (code as usize / 64, code as usize % 64);
    words.len().checked_sub(word + 1).is_some_and(|i| words[i] >> bit & 1 == 1)
}

/// The touchscreen (by the profile's name) and the keyboards and remotes (digits and a way to confirm), without
/// the devices taunus-hwd keeps for itself.
pub fn pick<'a>(
    devs: &'a [Dev],
    touch: Option<&str>,
    hwd: &[&str],
) -> (Option<&'a Dev>, Vec<&'a Dev>) {
    let screen = touch.and_then(|n| devs.iter().find(|d| d.name == n));
    let keys = devs
        .iter()
        .filter(|d| Some(*d) != screen && !hwd.contains(&d.name.as_str()))
        .filter(|d| {
            has_key(&d.keys, KEY_1)
                && [KEY_ENTER, KEY_KPENTER, KEY_OK].iter().any(|k| has_key(&d.keys, *k))
        })
        .collect();
    (screen, keys)
}

fn devices() -> Vec<Dev> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/sys/class/input").into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if !n.starts_with("event") {
            continue;
        }
        let read = |f: &str| {
            std::fs::read_to_string(e.path().join("device").join(f))
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        out.push(Dev {
            path: format!("/dev/input/{n}").into(),
            name: read("name"),
            keys: read("capabilities/key"),
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn ioctl_get_key(f: &File) -> Option<[u8; 96]> {
    let mut bits = [0u8; 96];
    // _IOC(_IOC_READ, 'E', 0x18, 96): the keys that are down
    let req = (2u64 << 30) | (96u64 << 16) | (0x45 << 8) | 0x18;
    (unsafe { libc::ioctl(f.as_raw_fd(), req as _, bits.as_mut_ptr()) } >= 0).then_some(bits)
}

fn touching(f: &File) -> bool {
    ioctl_get_key(f).is_some_and(|b| b[BTN_TOUCH / 8] >> (BTN_TOUCH % 8) & 1 == 1)
}

fn grab(f: &File) -> bool {
    let req = (1u64 << 30) | (4u64 << 16) | (0x45 << 8) | 0x90;
    unsafe { libc::ioctl(f.as_raw_fd(), req as _, 1 as libc::c_int) >= 0 }
}

/// Open and grab a device. A touchscreen is only taken while no finger is on it (the compositor would keep the
/// touch it saw going down).
fn take(d: &Dev, screen: bool) -> Result<File, String> {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&d.path)
        .map_err(|e| format!("{}: {e}", d.path.display()))?;
    if screen {
        let start = Instant::now();
        while touching(&f) {
            if start.elapsed() > Duration::from_secs(2) {
                return Err("a finger is on the screen".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    grab(&f).then_some(f).ok_or_else(|| {
        format!("{}: cannot grab: {}", d.path.display(), std::io::Error::last_os_error())
    })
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
        // the touchscreen has to be ours: without it the window could be driven by someone else's input
        let screen = match (touch_name, screen) {
            (Some(_), None) => return Err("the touchscreen is not there".into()),
            (_, Some(d)) => Some(take(d, true)?),
            _ => None,
        };
        let keys: Vec<File> = keys
            .into_iter()
            .filter_map(|d| take(d, false).map_err(|e| eprintln!("taunus-authd: pinpad: {e}")).ok())
            .collect();
        let _ = std::fs::create_dir_all(&c.runtime);
        let _ = std::fs::set_permissions(
            &c.runtime,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        );
        unsafe {
            libc::chown(
                std::ffi::CString::new(c.runtime.to_string_lossy().as_bytes()).unwrap().as_ptr(),
                uid,
                gid,
            )
        };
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

    /// The next request line; None when the window has closed the line.
    pub fn line(&mut self) -> Option<String> {
        self.sock.get_ref().set_read_timeout(Some(Duration::from_secs(2))).ok();
        let mut l = String::new();
        match self.sock.read_line(&mut l) {
            Ok(n) if n > 0 => Some(l.trim().to_string()),
            _ => None,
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

    fn dev(name: &str, keys: &str) -> Dev {
        Dev { path: format!("/dev/input/{name}").into(), name: name.into(), keys: keys.into() }
    }

    #[test]
    fn key_bitmaps() {
        // the words come highest first: the last one has keys 0 to 63
        assert!(
            has_key("10000004", KEY_1) && has_key("10000004", KEY_ENTER) && !has_key("10000004", 3)
        );
        // KEY_OK (352) is bit 32 of word 5
        assert!(has_key("100000000 0 0 0 0 0", KEY_OK));
        assert!(!has_key("", KEY_1));
        assert!(!has_key("1", 200));
    }

    #[test]
    fn the_screen_the_keyboards_and_nothing_else() {
        let devs = [
            dev("generic ft5x06 (3e)", "400"),
            dev("gpio-keys", "100000000000000"),
            dev("remote", "10000004"),
            dev("buttons", "4"),
            dev("mtk-pmic-keys", "10000004"),
        ];
        let (screen, keys) =
            pick(&devs, Some("generic ft5x06 (3e)"), &["gpio-keys", "mtk-pmic-keys"]);
        assert_eq!(screen.map(|d| d.name.as_str()), Some("generic ft5x06 (3e)"));
        // "buttons" has no way to confirm, the others are taunus-hwd's
        assert_eq!(keys.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["remote"]);
        assert!(pick(&devs, Some("gone"), &[]).0.is_none());
    }
}
