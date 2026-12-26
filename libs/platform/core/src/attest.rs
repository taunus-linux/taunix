//! Proof that the user entered the right passcode, for any program.
//!
//! A program that wants to know "is the person at the device really the user?" does not get a yes.
//! It makes a fresh random nonce, asks the shell (`request`), and gets back a token signed by
//! `taunus-authd` (a root service with a key no user program can read). The signature covers the
//! purpose, the nonce, the user id and the time, so a token cannot be forged, reused for another
//! purpose or request, or replayed later. The program checks it with the service's public key
//! (`verify`), which anybody may read (`/run/taunus-authd.pub`); nothing secret is needed.
//!
//! The passcode itself is checked inside taunus-authd, which only takes it from the shell (the
//! program that draws the passcode screen).
//!
//! Token: `taunus-auth-v1.<uid>.<purpose>.<nonce hex>.<issued>.<expires>.<signature hex>`, the
//! signature over `taunus-auth-v1|<uid>|<purpose>|<nonce hex>|<issued>|<expires>`.
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

pub const VERSION: &str = "taunus-auth-v1";
/// A token is good for this long (seconds).
pub const LIFETIME: u64 = 60;
pub const PUBLIC_KEY_FILE: &str = "/run/taunus-authd.pub";
pub const SERVICE_SOCKET: &str = crate::authd::SOCKET;

/// The nonce is random bytes from the asking program: 16 to 64 of them.
pub fn nonce_ok(nonce_hex: &str) -> bool {
    (32..=128).contains(&nonce_hex.len())
        && nonce_hex.len().is_multiple_of(2)
        && nonce_hex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// A purpose names what the proof is for ("factory-reset", "vault.open"): lower case letters,
/// digits, `.` `-` `_`.
pub fn purpose_ok(p: &str) -> bool {
    (1..=64).contains(&p.len())
        && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// What is signed.
pub fn message(uid: u32, purpose: &str, nonce_hex: &str, issued: u64, expires: u64) -> String {
    format!("{VERSION}|{uid}|{purpose}|{nonce_hex}|{issued}|{expires}")
}

/// The token for a signature.
pub fn token(
    uid: u32,
    purpose: &str,
    nonce_hex: &str,
    issued: u64,
    expires: u64,
    signature: &[u8],
) -> String {
    format!("{VERSION}.{uid}.{purpose}.{nonce_hex}.{issued}.{expires}.{}", hex::encode(signature))
}

#[derive(Debug, PartialEq)]
pub struct Proof {
    pub uid: u32,
    pub purpose: String,
    pub issued: u64,
    pub expires: u64,
}

/// Check a token against the service's public key, the purpose and the nonce it was asked for, at
/// time `now` (seconds since 1970).
pub fn verify_with(
    public_key: &[u8; 32],
    token: &str,
    purpose: &str,
    nonce_hex: &str,
    now: u64,
) -> Result<Proof, String> {
    let f: Vec<&str> = token.trim().split('.').collect();
    // the version contains no dot, the purpose may
    if f.len() < 7 || f[0] != VERSION {
        return Err("not a Taunus token".into());
    }
    let n = f.len();
    let (sig_hex, expires, issued, tok_nonce) = (f[n - 1], f[n - 2], f[n - 3], f[n - 4]);
    let tok_purpose = f[2..n - 4].join(".");
    let uid: u32 = f[1].parse().map_err(|_| "bad user")?;
    let (issued, expires): (u64, u64) =
        (issued.parse().map_err(|_| "bad time")?, expires.parse().map_err(|_| "bad time")?);
    if tok_purpose != purpose {
        return Err("the proof is for something else".into());
    }
    if tok_nonce != nonce_hex {
        return Err("the proof answers another request".into());
    }
    let sig = hex::decode(sig_hex).map_err(|_| "bad signature")?;
    let sig = Signature::from_slice(&sig).map_err(|_| "bad signature")?;
    let key = VerifyingKey::from_bytes(public_key).map_err(|_| "bad public key")?;
    key.verify(message(uid, purpose, nonce_hex, issued, expires).as_bytes(), &sig)
        .map_err(|_| "signature does not match")?;
    if now < issued.saturating_sub(5) || now > expires {
        return Err("the proof has expired".into());
    }
    Ok(Proof { uid, purpose: purpose.into(), issued, expires })
}

/// The service's public key.
pub fn public_key() -> Result<[u8; 32], String> {
    let s =
        std::fs::read_to_string(PUBLIC_KEY_FILE).map_err(|e| format!("{PUBLIC_KEY_FILE}: {e}"))?;
    hex::decode(s.trim())
        .ok()
        .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
        .ok_or_else(|| "bad public key file".into())
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `verify_with` with the installed key and the current time.
pub fn verify(token: &str, purpose: &str, nonce_hex: &str) -> Result<Proof, String> {
    verify_with(&public_key()?, token, purpose, nonce_hex, now())
}

/// The socket the shell listens on for requests.
pub fn request_socket() -> PathBuf {
    crate::paths::runtime_dir().join("taunus-auth.sock")
}

/// Ask the user to enter the passcode (the shell shows the screen) and return the signed token for
/// `purpose` and `nonce_hex`. Blocks until the user answers (up to two minutes). Check it with
/// `verify`.
pub fn request(purpose: &str, nonce_hex: &str) -> Result<String, String> {
    if !purpose_ok(purpose) || !nonce_ok(nonce_hex) {
        return Err("bad purpose or nonce".into());
    }
    let mut s = UnixStream::connect(request_socket())
        .map_err(|e| format!("the shell is not reachable: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(125))).ok();
    writeln!(s, "{purpose} {nonce_hex}").map_err(|e| e.to_string())?;
    let mut out = String::new();
    s.read_to_string(&mut out).map_err(|e| e.to_string())?;
    let out = out.trim();
    if out.starts_with(VERSION) {
        Ok(out.to_string())
    } else {
        Err(if out.is_empty() { "no answer".into() } else { out.to_string() })
    }
}

/// Shell only (the service refuses everybody else): let the service check the passcode `code` and
/// sign the proof. Err("wrong") = wrong code.
pub fn service_attest(purpose: &str, nonce_hex: &str, code: &str) -> Result<String, String> {
    let out = service(&format!("attest {purpose} {nonce_hex} {code}"))?;
    if out.starts_with(VERSION) {
        Ok(out)
    } else {
        Err(out)
    }
}

/// One request to the service, its answer line. Only the shell and Settings are answered.
pub fn service(line: &str) -> Result<String, String> {
    crate::authd::request(line)
}

/// A fresh random nonce (32 bytes, hex).
pub fn new_nonce() -> String {
    let mut n = [0u8; 32];
    getrandom::getrandom(&mut n).expect("random");
    hex::encode(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn issue(sk: &SigningKey, purpose: &str, nonce: &str, issued: u64) -> String {
        let exp = issued + LIFETIME;
        let sig = sk.sign(message(1000, purpose, nonce, issued, exp).as_bytes());
        token(1000, purpose, nonce, issued, exp, &sig.to_bytes())
    }

    #[test]
    fn a_good_token_verifies_and_a_changed_one_does_not() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let pk = sk.verifying_key().to_bytes();
        let nonce = "ab".repeat(16);
        let t = issue(&sk, "vault.open", &nonce, 1000);
        let p = verify_with(&pk, &t, "vault.open", &nonce, 1010).unwrap();
        assert_eq!((p.uid, p.expires), (1000, 1060));
        // other purpose, other request, too late, other key, changed text
        assert!(verify_with(&pk, &t, "other", &nonce, 1010).is_err());
        assert!(verify_with(&pk, &t, "vault.open", &"cd".repeat(16), 1010).is_err());
        assert!(verify_with(&pk, &t, "vault.open", &nonce, 1061).is_err());
        assert!(verify_with(
            &SigningKey::from_bytes(&[8u8; 32]).verifying_key().to_bytes(),
            &t,
            "vault.open",
            &nonce,
            1010
        )
        .is_err());
        assert!(verify_with(&pk, &t.replace(".1000.", ".0."), "vault.open", &nonce, 1010).is_err());
    }

    #[test]
    fn inputs_are_checked() {
        assert!(
            nonce_ok(&"0f".repeat(16))
                && !nonce_ok("0f")
                && !nonce_ok(&"0F".repeat(16))
                && !nonce_ok(&"zz".repeat(16))
        );
        assert!(
            purpose_ok("factory-reset")
                && purpose_ok("a.b_c")
                && !purpose_ok("")
                && !purpose_ok("A")
                && !purpose_ok("a b")
                && !purpose_ok("a|b")
        );
    }

    #[test]
    fn a_purpose_with_dots_round_trips() {
        let sk = SigningKey::from_bytes(&[3u8; 32]);
        let nonce = "11".repeat(16);
        let t = issue(&sk, "app.vault.open", &nonce, 50);
        assert!(
            verify_with(&sk.verifying_key().to_bytes(), &t, "app.vault.open", &nonce, 60).is_ok()
        );
    }
}
