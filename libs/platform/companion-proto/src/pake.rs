//! The 6 digit code, checked with SPAKE2 (Ed25519 group) and bound to the TLS connection, so that it cannot be
//! guessed offline and a man in the middle fails.
//!
//! Phone is side A (identity "taunus-phone"), device side B ("taunus-device"). Both confirm with
//! `HMAC-SHA256(k, "phone" | "device")`, `k` = HKDF-SHA256(salt = TLS exporter, ikm = SPAKE2 key,
//! info = "taunus code v1"). The phone confirms first (`code.confirm`); the device answers with its MAC only
//! when the phone's was right.
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// The TLS exporter (RFC 8446 7.5) both sides take: label, no context, [`EXPORTER_LEN`] bytes.
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-taunus-code";
pub const EXPORTER_LEN: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Phone,
    Device,
}

/// One exchange; [`finish`](Self::finish) uses it up.
pub struct Pake {
    side: Side,
    state: Spake2<Ed25519Group>,
}

/// The confirmation keys of a finished exchange.
pub struct Keys {
    side: Side,
    key: [u8; 32],
}

impl Pake {
    /// Returns the message to send to the other side.
    pub fn start(side: Side, code: &str) -> (Pake, Vec<u8>) {
        let password = Password::new(code.as_bytes());
        let (a, b) = (Identity::new(b"taunus-phone"), Identity::new(b"taunus-device"));
        let (state, msg) = match side {
            Side::Phone => Spake2::<Ed25519Group>::start_a(&password, &a, &b),
            Side::Device => Spake2::<Ed25519Group>::start_b(&password, &a, &b),
        };
        (Pake { side, state }, msg)
    }

    /// None: not a SPAKE2 message. A wrong code is not seen here but by [`Keys::check`].
    pub fn finish(self, theirs: &[u8], exporter: &[u8; EXPORTER_LEN]) -> Option<Keys> {
        let shared = self.state.finish(theirs).ok()?;
        let mut key = [0; 32];
        Hkdf::<Sha256>::new(Some(exporter), &shared).expand(b"taunus code v1", &mut key).ok()?;
        Some(Keys { side: self.side, key })
    }
}

impl Keys {
    fn mac(&self, side: Side) -> Hmac<Sha256> {
        let mut m = Hmac::<Sha256>::new_from_slice(&self.key).expect("any key length");
        m.update(match side {
            Side::Phone => b"phone",
            Side::Device => b"device",
        });
        m
    }

    /// The MAC to send.
    pub fn mine(&self) -> [u8; 32] {
        self.mac(self.side).finalize().into_bytes().into()
    }

    /// Whether the other side's MAC is right (same code, same TLS connection).
    pub fn check(&self, theirs: &[u8]) -> bool {
        let other = match self.side {
            Side::Phone => Side::Device,
            Side::Device => Side::Phone,
        };
        self.mac(other).verify_slice(theirs).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(phone_code: &str, device_code: &str, phone_tls: u8, device_tls: u8) -> (bool, bool) {
        let (p, pm) = Pake::start(Side::Phone, phone_code);
        let (d, dm) = Pake::start(Side::Device, device_code);
        let p = p.finish(&dm, &[phone_tls; 32]).unwrap();
        let d = d.finish(&pm, &[device_tls; 32]).unwrap();
        (d.check(&p.mine()), p.check(&d.mine()))
    }

    #[test]
    fn code_and_connection_must_match() {
        assert_eq!(run("482913", "482913", 1, 1), (true, true));
        assert_eq!(run("482913", "482914", 1, 1), (false, false));
        assert_eq!(run("482913", "482913", 1, 2), (false, false));
    }

    #[test]
    fn nonsense_and_reflection() {
        let (p, pm) = Pake::start(Side::Phone, "000000");
        assert!(p.finish(&pm, &[0; 32]).is_none(), "its own message back");
        let (p, _) = Pake::start(Side::Phone, "000000");
        assert!(p.finish(b"junk", &[0; 32]).is_none());
        // a phone cannot confirm itself with its own MAC
        let (p, _) = Pake::start(Side::Phone, "000000");
        let (_, dm) = Pake::start(Side::Device, "000000");
        let k = p.finish(&dm, &[0; 32]).unwrap();
        assert!(!k.check(&k.mine()));
    }
}
