//! A bundle is ours if `skill.sig` is an ed25519 signature of its `bundle::message` under the
//! image's skill key.
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use std::path::Path;

/// The installed public key (`KEY_FILE`).
pub fn installed_key() -> Result<[u8; 32], String> {
    let text = std::fs::read_to_string(crate::KEY_FILE)
        .map_err(|e| format!("{}: {e}", crate::KEY_FILE))?;
    parse_key(&text)
}

/// A public key as it is written in `KEY_FILE`: 32 bytes of base64.
pub fn parse_key(text: &str) -> Result<[u8; 32], String> {
    B64.decode(text.trim())
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or_else(|| "the skill key is not 32 bytes of base64".into())
}

/// Ok when the folder is exactly what was signed.
pub fn bundle(dir: &Path, key: &[u8; 32]) -> Result<(), String> {
    let sig = std::fs::read_to_string(dir.join(crate::SIG_FILE))
        .map_err(|_| "not signed (no skill.sig)".to_string())?;
    let sig: [u8; 64] = B64
        .decode(sig.trim())
        .ok()
        .and_then(|s| s.try_into().ok())
        .ok_or("skill.sig is not 64 bytes of base64")?;
    let message = crate::bundle::message(dir)?;
    let key = VerifyingKey::from_bytes(key).map_err(|_| "the skill key is not valid")?;
    key.verify(&message, &Signature::from_bytes(&sig))
        .map_err(|_| "the signature does not match (changed, or not signed by Taunus)".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed(sk: &SigningKey) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("skill.json"), "{}").unwrap();
        std::fs::write(d.path().join("main.rb"), "puts 1").unwrap();
        let sig = sk.sign(&crate::bundle::message(d.path()).unwrap());
        std::fs::write(d.path().join("skill.sig"), B64.encode(sig.to_bytes())).unwrap();
        d
    }

    #[test]
    fn only_the_untouched_bundle_of_our_key() {
        let sk = SigningKey::from_bytes(&[7; 32]);
        let key = sk.verifying_key().to_bytes();
        let d = signed(&sk);
        assert_eq!(bundle(d.path(), &key), Ok(()));
        let other = SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes();
        assert!(bundle(d.path(), &other).is_err(), "someone else's key");
        std::fs::write(d.path().join("extra.rb"), "").unwrap();
        assert!(bundle(d.path(), &key).is_err(), "a file added");
        std::fs::remove_file(d.path().join("extra.rb")).unwrap();
        std::fs::write(d.path().join("main.rb"), "puts 2").unwrap();
        assert!(bundle(d.path(), &key).is_err(), "a file changed");
        let d = signed(&sk);
        std::fs::remove_file(d.path().join("main.rb")).unwrap();
        assert!(bundle(d.path(), &key).is_err(), "a file removed");
        std::fs::remove_file(d.path().join("skill.sig")).unwrap();
        assert!(bundle(d.path(), &key).is_err(), "unsigned");
    }
}
