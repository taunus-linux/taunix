//! Who may connect: the handshake, the session user's allowed computers, the popup on the device,
//! and the root daemon's authorization.
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use tdt::keys::{self, fingerprint, hex};
use tdt::proto::{self, read_frame, Kind};

use crate::{config_dir, role, root_mode, send, Out, AUTH, DEVICE_KEY};

const AUTH_FILE: &str = "/run/taunus-rootdebug";

/// The root daemon's authorization (written by taunus-authd): expiry (0 = never) and the allowed
/// keys. Only a file of root (or of this daemon's own user, for the tests) that nobody else may
/// write counts.
fn root_auth(path: &std::path::Path) -> Option<(u64, Vec<String>)> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path).ok()?;
    if (m.uid() != 0 && m.uid() != unsafe { libc::geteuid() })
        || m.mode() & 0o022 != 0
        || !m.is_file()
    {
        eprintln!("tdtd: {} is not root's own file, ignored", path.display());
        return None;
    }
    parse_auth(&fs::read_to_string(path).ok()?)
}

fn parse_auth(s: &str) -> Option<(u64, Vec<String>)> {
    let mut expires = None;
    let mut keys = Vec::new();
    for l in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match l.split_once(' ') {
            Some(("expires", v)) => expires = Some(v.trim().parse().ok()?),
            Some(("key", k))
                if k.len() == 64
                    && k.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) =>
            {
                keys.push(k.to_string())
            }
            _ => return None,
        }
    }
    Some((expires?, keys))
}

/// Seconds since boot: the clock taunus-authd stamps the expiry with (the wall clock can be stepped
/// back).
fn now() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t) };
    t.tv_sec.max(0) as u64
}

/// Why the root daemon refuses this key, if it does.
fn root_refusal(auth: Option<(u64, Vec<String>)>, key: &str, now: u64) -> Option<&'static str> {
    let Some((expires, keys)) = auth else { return Some("rooted debugging is off on the device") };
    if expires != 0 && now >= expires {
        return Some("rooted debugging has run out: turn it on again on the device");
    }
    if !keys.iter().any(|k| k == key) {
        return Some(
            "this computer is not the one chosen for rooted debugging on the device \
             (Settings > Developer)",
        );
    }
    None
}

fn authorized() -> HashMap<String, String> {
    let mut m = HashMap::new();
    if let Ok(s) = fs::read_to_string(config_dir().join("tdt-authorized")) {
        for l in s.lines() {
            let (k, name) = l.split_once(' ').unwrap_or((l, ""));
            m.insert(k.to_string(), name.trim().to_string());
        }
    }
    m
}

/// Ask the shell to show the "Allow this computer?" popup; its answer lands in
/// `tdt-auth/<key>` ("allow" or "deny"). Waits up to 60 s.
fn ask_user(public: &[u8; 32], peer: &str) -> bool {
    let dir = config_dir().join("tdt-auth");
    let _ = fs::create_dir_all(&dir);
    let key = hex(public);
    let answer = dir.join(&key);
    let _ = fs::remove_file(&answer);
    let sock = std::env::var("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("taunus-shell.sock"));
    let sent = sock
        .ok()
        .and_then(|p| UnixStream::connect(p).ok())
        .and_then(|mut s| s.write_all(format!("tdtauth {} {}", key, peer).as_bytes()).ok());
    if sent.is_none() {
        return false;
    }
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(60) {
        if let Ok(a) = fs::read_to_string(&answer) {
            let _ = fs::remove_file(&answer);
            return a.trim() == "allow";
        }
        thread::sleep(Duration::from_millis(250));
    }
    false
}

pub(crate) fn handshake(stream: &mut TcpStream, out: &Out) -> io::Result<bool> {
    let key = DEVICE_KEY.get().expect("device key");
    let device = key.verifying_key().to_bytes();
    let nonce = keys::random_bytes::<32>()?;
    send(out, Kind::Hello, &[&[proto::VERSION, role()][..], &device, &nonce].concat())?;
    let (kind, p) = read_frame(stream)?;
    if kind != Kind::Auth || p.len() != 128 {
        send(out, Kind::Deny, b"bad auth frame (update tdt on the computer)")?;
        return Ok(false);
    }
    let public: [u8; 32] = p[..32].try_into().unwrap();
    let client_nonce: [u8; 32] = p[32..64].try_into().unwrap();
    let sig: [u8; 64] = p[64..].try_into().unwrap();
    if !keys::verify(&public, &keys::client_message(role(), &device, &nonce, &client_nonce), &sig) {
        send(out, Kind::Deny, b"bad signature")?;
        return Ok(false);
    }
    send(
        out,
        Kind::Proof,
        &keys::sign(key, &keys::device_message(role(), &public, &nonce, &client_nonce)),
    )?;
    if root_mode() {
        // only what taunus-authd decided; nothing the session user can write
        let auth =
            root_auth(AUTH.get().map(PathBuf::as_path).unwrap_or(std::path::Path::new(AUTH_FILE)));
        if let Some(why) = root_refusal(auth, &hex(&public), now()) {
            send(out, Kind::Deny, why.as_bytes())?;
            return Ok(false);
        }
        send(out, Kind::Ok, b"")?;
        return Ok(true);
    }
    if authorized().contains_key(&hex(&public)) {
        send(out, Kind::Ok, b"")?;
        return Ok(true);
    }
    send(out, Kind::Wait, fingerprint(&public).as_bytes())?;
    let peer = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    if ask_user(&public, &peer) {
        send(out, Kind::Ok, b"")?;
        Ok(true)
    } else {
        send(out, Kind::Deny, b"denied on the device")?;
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_authorization() {
        let k = "ab".repeat(32);
        let a = parse_auth(&format!("expires 100\nkey {k}\n"));
        assert_eq!(a, Some((100, vec![k.clone()])));
        assert_eq!(root_refusal(a.clone(), &k, 99), None);
        assert!(root_refusal(a.clone(), &k, 100).unwrap().contains("run out"));
        assert!(root_refusal(a, &"cd".repeat(32), 99).unwrap().contains("not the one"));
        assert!(root_refusal(None, &k, 0).unwrap().contains("off"));
        // 0 = never runs out (debug builds)
        assert_eq!(root_refusal(parse_auth(&format!("expires 0\nkey {k}\n")), &k, u64::MAX), None);
        // anything odd: no authorization at all
        assert_eq!(parse_auth(&format!("key {k}\n")), None);
        assert_eq!(parse_auth(&format!("expires 1\nkey {}\n", "AB".repeat(32))), None);
        assert_eq!(parse_auth(&format!("expires 1\nkey {k}\nnet any\n")), None);
    }

    #[test]
    fn only_root_files_count() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("tdtd-auth-{}", std::process::id()));
        fs::write(&p, format!("expires 0\nkey {}\n", "ab".repeat(32))).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(root_auth(&p).is_some());
        fs::set_permissions(&p, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(root_auth(&p).is_none());
        fs::remove_file(&p).unwrap();
        assert!(root_auth(&p).is_none());
    }
}
