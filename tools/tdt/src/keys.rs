//! ed25519 identities (this computer's, the device daemons'), the handshake signatures, key files
//! and the computer's pinned device keys (known_hosts).
//!
//! Both signatures name the daemon (`u` user, `r` root) and both keys and nonces, so a signature
//! for one daemon or one connection is worth nothing on another (a program on the device relaying
//! the user daemon's handshake to the root daemon gets nothing).
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use crate::proto::{AUTH_TAG, HOST_TAG};

pub fn random_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// Short form shown in the confirmation popup: the first 8 bytes in groups of 2.
pub fn fingerprint(public: &[u8; 32]) -> String {
    public[..8].chunks(2).map(hex).collect::<Vec<_>>().join(":")
}

/// `~/.config/tdt/key` (hex secret, mode 0600), created on first use.
pub fn host_key() -> io::Result<SigningKey> {
    key_file(&config_dir("tdt").join("key"))
}

/// A key in `path` (hex secret, mode 0600; its directory 0700 when made here), created on first
/// use.
pub fn key_file(path: &std::path::Path) -> io::Result<SigningKey> {
    if let Ok(s) = fs::read_to_string(path) {
        if let Some(b) = unhex(s.trim()).and_then(|v| <[u8; 32]>::try_from(v).ok()) {
            return Ok(SigningKey::from_bytes(&b));
        }
    }
    if let Some(dir) = path.parent() {
        if !dir.exists() {
            fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            }
        }
    }
    let secret = random_bytes::<32>()?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, hex(&secret) + "\n")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, path)?;
    Ok(SigningKey::from_bytes(&secret))
}

pub fn config_dir(app: &str) -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join(app)
}

/// What the computer signs: it talks to this daemon (`role`), this device key, this connection.
pub fn client_message(
    role: u8,
    device: &[u8; 32],
    device_nonce: &[u8; 32],
    client_nonce: &[u8; 32],
) -> Vec<u8> {
    [AUTH_TAG, &[role], device, device_nonce, client_nonce].concat()
}

/// What the daemon signs back: it is this daemon, answering this computer on this connection.
pub fn device_message(
    role: u8,
    client: &[u8; 32],
    device_nonce: &[u8; 32],
    client_nonce: &[u8; 32],
) -> Vec<u8> {
    [HOST_TAG, &[role], client, device_nonce, client_nonce].concat()
}

pub fn sign(key: &SigningKey, msg: &[u8]) -> [u8; 64] {
    key.sign(msg).to_bytes()
}

pub fn verify(public: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(public)
        .and_then(|k| k.verify(msg, &Signature::from_bytes(sig)))
        .is_ok()
}

/// What the computer knew about a device key.
#[derive(Debug, PartialEq)]
pub enum Pin {
    /// first connection: now remembered
    New,
    Same,
}

/// `~/.config/tdt/known_hosts`: `HOST ROLE KEYHEX` per line.
pub fn known_hosts() -> PathBuf {
    config_dir("tdt").join("known_hosts")
}

/// The known_hosts text; empty when there is no file yet.
fn read_known(file: &std::path::Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        r => r,
    }
}

/// Compare the device key of `host` (role `u`/`r`) with the remembered one; remember it the first
/// time. Err: it changed (another device, a reset device, or someone in between).
pub fn pin(file: &std::path::Path, host: &str, role: u8, key: &[u8; 32]) -> Result<Pin, String> {
    let role = (role as char).to_string();
    // an unreadable list is not an empty one: the key would be taken for a new one
    let text = read_known(file).map_err(|e| format!("{}: {e}", file.display()))?;
    for l in text.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if let [h, r, k] = f[..] {
            if h == host && r == role {
                return if k == hex(key) {
                    Ok(Pin::Same)
                } else {
                    Err(format!(
                        "the device key of {host} changed (was {}, now {})",
                        fingerprint(&unhex(k).and_then(|v| v.try_into().ok()).unwrap_or([0; 32])),
                        fingerprint(key)
                    ))
                };
            }
        }
    }
    if let Some(d) = file.parent() {
        let _ = fs::create_dir_all(d);
    }
    let mut out = text;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("{host} {role} {}\n", hex(key)));
    fs::write(file, out).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Pin::New)
}

/// Forget the device keys of `host`; true if there were any.
pub fn forget(file: &std::path::Path, host: &str) -> io::Result<bool> {
    let text = read_known(file)?;
    let keep: Vec<&str> =
        text.lines().filter(|l| l.split_whitespace().next() != Some(host)).collect();
    let gone = keep.len() != text.lines().count();
    if gone {
        fs::write(file, keep.iter().map(|l| format!("{l}\n")).collect::<String>())?;
    }
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_bound_to_daemon_key_and_connection() {
        let pc = SigningKey::from_bytes(&[7u8; 32]);
        let dev = SigningKey::from_bytes(&[8u8; 32]).verifying_key().to_bytes();
        let (n1, n2) = ([1u8; 32], [2u8; 32]);
        let sig = sign(&pc, &client_message(b'u', &dev, &n1, &n2));
        let public = pc.verifying_key().to_bytes();
        assert!(verify(&public, &client_message(b'u', &dev, &n1, &n2), &sig));
        // the root daemon, another device key, another connection: no
        assert!(!verify(&public, &client_message(b'r', &dev, &n1, &n2), &sig));
        assert!(!verify(&public, &client_message(b'u', &[9u8; 32], &n1, &n2), &sig));
        assert!(!verify(&public, &client_message(b'u', &dev, &n2, &n2), &sig));
        // the daemon's own answer is no client signature
        assert_ne!(client_message(b'u', &dev, &n1, &n2), device_message(b'u', &dev, &n1, &n2));
    }

    #[test]
    fn unreadable_known_hosts_pins_nothing() {
        let f = std::env::temp_dir().join(format!("tdt-unreadable-{}", std::process::id()));
        fs::write(&f, [0xff, 0xfe]).unwrap();
        assert!(pin(&f, "h", b'u', &[1; 32]).is_err());
        assert!(forget(&f, "h").is_err());
        assert_eq!(fs::read(&f).unwrap(), [0xff, 0xfe]);
        fs::remove_file(&f).unwrap();
    }

    #[test]
    fn device_keys_are_pinned() {
        let f = std::env::temp_dir().join(format!("tdt-known-{}", std::process::id()));
        let _ = fs::remove_file(&f);
        assert_eq!(pin(&f, "172.16.42.1", b'u', &[1; 32]), Ok(Pin::New));
        assert_eq!(pin(&f, "172.16.42.1", b'u', &[1; 32]), Ok(Pin::Same));
        assert_eq!(pin(&f, "172.16.42.1", b'r', &[2; 32]), Ok(Pin::New));
        assert!(pin(&f, "172.16.42.1", b'u', &[3; 32]).unwrap_err().contains("changed"));
        assert_eq!(pin(&f, "10.0.0.2", b'u', &[3; 32]), Ok(Pin::New));
        assert!(forget(&f, "172.16.42.1").unwrap());
        assert_eq!(pin(&f, "172.16.42.1", b'u', &[3; 32]), Ok(Pin::New));
        assert_eq!(pin(&f, "10.0.0.2", b'u', &[3; 32]), Ok(Pin::Same));
        fs::remove_file(&f).unwrap();
    }

    #[test]
    fn hex_round_trip() {
        assert_eq!(unhex(&hex(&[0, 1, 254, 255])).unwrap(), vec![0, 1, 254, 255]);
        assert!(unhex("abc").is_none() && unhex("zz").is_none());
    }
}
