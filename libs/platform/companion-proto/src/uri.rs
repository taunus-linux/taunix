//! The QR code on the device's code card: `taunus://code?v=1&c=482913&k=<base64url SHA-256 of its certificate>`.
use crate::{code_ok, Fingerprint, VERSION};

#[derive(Clone, Debug, PartialEq)]
pub struct CodeUri {
    /// six digits, leading zeros kept
    pub code: String,
    /// what the TLS certificate must hash to
    pub device: Fingerprint,
}

impl CodeUri {
    pub fn to_uri(&self) -> String {
        format!("taunus://code?v={VERSION}&c={}&k={}", self.code, self.device.base64())
    }

    /// None: not a Taunus code of this version.
    pub fn parse(s: &str) -> Option<CodeUri> {
        let query = s.trim().strip_prefix("taunus://code?")?;
        let get = |key: &str| {
            query
                .split('&')
                .filter_map(|p| p.split_once('='))
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v)
        };
        if get("v")?.parse::<u32>().ok()? != VERSION {
            return None;
        }
        let code = get("c").filter(|c| code_ok(c))?.to_string();
        Some(CodeUri { code, device: Fingerprint::from_base64(get("k")?)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let u = CodeUri { code: "004213".into(), device: Fingerprint::of(b"cert") };
        let s = u.to_uri();
        assert!(s.starts_with("taunus://code?v=1&c=004213&k=") && !s.ends_with('='));
        assert_eq!(CodeUri::parse(&s), Some(u));
        for bad in [
            "taunus://code?v=2&c=004213&k=x",
            "taunus://code?v=1&c=4213&k=x",
            "https://example.com",
            &s[..s.len() - 2],
        ] {
            assert_eq!(CodeUri::parse(bad), None, "{bad}");
        }
        assert_eq!(
            Fingerprint::from_hex(&Fingerprint::of(b"x").hex()),
            Some(Fingerprint::of(b"x"))
        );
    }
}
