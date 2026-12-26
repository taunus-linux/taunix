//! The input devices of the passcode window: which ones it gets, and opening and grabbing them.
use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const KEY_1: u16 = 2;
const KEY_ENTER: u16 = 28;
const KEY_KPENTER: u16 = 96;
const KEY_OK: u16 = 352;
const BTN_TOUCH: usize = 0x14a;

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

/// The touchscreen (by the profile's name) and the keyboards and remotes (digits and a way to
/// confirm), without the devices taunus-hwd keeps for itself.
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

pub(super) fn devices() -> Vec<Dev> {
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
    // _IOW('E', 0x90, int): EVIOCGRAB
    let req = (1u64 << 30) | (4u64 << 16) | (0x45 << 8) | 0x90;
    unsafe { libc::ioctl(f.as_raw_fd(), req as _, 1 as libc::c_int) >= 0 }
}

/// Open and grab a device. A touchscreen is only taken while no finger is on it (the compositor
/// would keep the touch it saw going down).
pub(super) fn take(d: &Dev, screen: bool) -> Result<File, String> {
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
