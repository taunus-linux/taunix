//! Rooted debugging (tdt --root): taunus-authd (root) decides, and writes what tdtd --root reads:
//! the authorization in /run/taunus-rootdebug (tmpfs, so gone after a restart). Anybody may read it
//! (public keys and a time), only root writes it. One item per line:
//!   expires <seconds since boot (CLOCK_BOOTTIME, which nobody can set back); 0 = never>
//!   key <hex public key>
//!
//! Release builds: one computer, the passcode (6+ digits), USB only, off after a restart or after
//! LIFETIME.
//! Debug builds (BUILD_TYPE=debug): a confirm tap, every allowed computer, Wi-Fi too, "Keep" after
//! a restart.
//! The shell asks taunus-authd (`service`); Settings only reads the state.
use std::path::Path;

pub const FILE: &str = "/run/taunus-rootdebug";
/// Release: rooted debugging ends by itself after this long (seconds).
pub const LIFETIME: u64 = 8 * 3600;
/// Release: digits the passcode needs before rooted debugging can be turned on.
pub const MIN_PASSCODE: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Auth {
    /// seconds since boot ([`boot_now`]), 0 = never
    pub expires: u64,
    /// allowed computers (hex ed25519 public keys)
    pub keys: Vec<String>,
}

impl Auth {
    pub fn parse(s: &str) -> Option<Auth> {
        let mut expires = None;
        let mut keys = Vec::new();
        for l in s.lines() {
            match l.trim().split_once(' ') {
                Some(("expires", v)) => expires = Some(v.trim().parse().ok()?),
                Some(("key", k)) if key_ok(k.trim()) => keys.push(k.trim().to_string()),
                _ if l.trim().is_empty() => {}
                _ => return None,
            }
        }
        (!keys.is_empty()).then_some(Auth { expires: expires?, keys })
    }

    pub fn render(&self) -> String {
        let mut s = format!("expires {}\n", self.expires);
        for k in &self.keys {
            s += &format!("key {k}\n");
        }
        s
    }

    pub fn valid_at(&self, now: u64) -> bool {
        self.expires == 0 || now < self.expires
    }
}

/// A public key as tdt sends it: 32 bytes, lower case hex.
pub fn key_ok(k: &str) -> bool {
    k.len() == 64 && k.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// What `tdt key` prints on the computer: the first 8 bytes in groups of 2.
pub fn fingerprint(key: &str) -> String {
    key.get(..16)
        .unwrap_or(key)
        .as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join(":")
}

pub fn read_in(path: &Path) -> Option<Auth> {
    Auth::parse(&std::fs::read_to_string(path).ok()?)
}

/// Seconds since boot, suspend included: the wall clock can be stepped back (a spoofed time
/// server).
pub fn boot_now() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) };
    t.tv_sec.max(0) as u64
}

/// Wall clock time (seconds since 1970) of an expiry, to show it.
pub fn expiry_wall(expires: u64) -> i64 {
    crate::attest::now() as i64 + expires as i64 - boot_now() as i64
}

/// Rooted debugging right now: the authorization, if there is one and it has not run out.
pub fn state() -> Option<Auth> {
    read_in(Path::new(FILE)).filter(|a| a.valid_at(boot_now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_files() {
        let a = Auth { expires: 1234, keys: vec!["ab".repeat(32), "0f".repeat(32)] };
        assert_eq!(Auth::parse(&a.render()), Some(a.clone()));
        assert!(a.valid_at(1233) && !a.valid_at(1234));
        assert!(Auth { expires: 0, keys: vec![] }.valid_at(u64::MAX));
        // no key, no expiry, a bad key, something unknown
        assert_eq!(Auth::parse("expires 5\n"), None);
        assert_eq!(Auth::parse(&format!("key {}\n", "ab".repeat(32))), None);
        assert_eq!(Auth::parse(&format!("expires 5\nkey {}\n", "AB".repeat(32))), None);
        assert_eq!(Auth::parse(&format!("expires 5\nkey {}\nnet any\n", "ab".repeat(32))), None);
    }

    #[test]
    fn fingerprint_matches_tdt() {
        // tdt::keys::fingerprint: the first 8 bytes, 2 per group
        assert_eq!(fingerprint(&"0123456789abcdef".repeat(4)), "0123:4567:89ab:cdef");
        assert!(
            key_ok(&"0a".repeat(32))
                && !key_ok("0a")
                && !key_ok(&"0A".repeat(32))
                && !key_ok(&"zz".repeat(32))
        );
    }
}
