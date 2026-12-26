//! Over-the-air updates, the part worth testing: the signed manifest (docs/OTA.md), the rules for
//! taking an update, and the status line taunus-updated answers its clients with.
use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

/// Where Settings (any program of the session) talks to taunus-updated: one request line, one
/// status line back.
pub const SOCKET: &str = "/run/taunus-updated.sock";
/// The public half of the release signing key, raw 32 bytes in base64; in every image.
pub const KEY_FILE: &str = "/usr/share/taunus/update-key.pub";
/// The update server (R2 behind a custom domain); `TAUNUS_UPDATE_URL` replaces it for tests.
pub const BASE_URL: &str = "https://updates.taunus-linux.org";
/// What taunus-flash is given: on /data, so a 1 GB image does not need RAM.
pub const DIR: &str = "/data/update";

/// A release's latest.json (docs/OTA.md).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub device: String,
    pub channel: String,
    pub version: String,
    pub build: String,
    pub image: Image,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Image {
    pub kind: String,
    /// a file name (never a URL or a path), next to the other files of the release
    pub file: String,
    pub size: u64,
    /// of the .gz file as downloaded
    pub sha256: String,
    /// of the unpacked image: what taunus-flash checks
    pub image_sha256: String,
}

/// The manifest's bytes, if `sig` (base64) is a valid signature of them under `key` (base64, 32
/// bytes). The manifest is parsed only after this: nothing unsigned is ever interpreted.
pub fn verify(manifest: &[u8], sig: &str, key: &str) -> Result<Manifest, String> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let key: [u8; 32] = b64
        .decode(key.trim())
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or("the update key is not 32 bytes")?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| "the update key is not valid")?;
    let sig: [u8; 64] = b64
        .decode(sig.trim())
        .ok()
        .and_then(|s| s.try_into().ok())
        .ok_or("the signature is not 64 bytes")?;
    key.verify(manifest, &Signature::from_bytes(&sig))
        .map_err(|_| "the signature does not match")?;
    let m: Manifest = serde_json::from_slice(manifest).map_err(|e| format!("manifest: {e}"))?;
    if m.format != 1 {
        return Err(format!("manifest format {} is not supported", m.format));
    }
    let sum = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    if !sum(&m.image.sha256)
        || !sum(&m.image.image_sha256)
        || m.image.kind != "rootfs"
        || m.image.size == 0
    {
        return Err("the manifest's image entry is not valid".into());
    }
    let plain = |s: &str| {
        !s.is_empty()
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !s.starts_with('.')
    };
    if !plain(&m.image.file) || !plain(&m.version) {
        return Err("the manifest names a file or version that is not a plain name".into());
    }
    Ok(m)
}

/// `20261202-175443-release` → ("20261202-175443", "release").
fn split_build(b: &str) -> Option<(&str, &str)> {
    let (stamp, kind) = b.trim().rsplit_once('-')?;
    let ok = stamp.len() == 15
        && stamp.as_bytes()[8] == b'-'
        && stamp.bytes().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit());
    (ok && !kind.is_empty()).then_some((stamp, kind))
}

/// What taking `m` on this device would be.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Newer,
    UpToDate,
}

/// May this device take `m`? `device` is the profile id, `running` /etc/taunus-build. Never a
/// downgrade, never another device's image, never another build type (a debug device keeps its
/// debug tools, see `cargo xtask sync`).
pub fn judge(m: &Manifest, device: &str, running: &str) -> Result<Verdict, String> {
    if m.device != device {
        return Err(format!("the update is for {}, this is {device}", m.device));
    }
    let Some((new, new_kind)) = split_build(&m.build) else {
        return Err(format!("build id {:?} is not valid", m.build));
    };
    if new_kind != "release" {
        return Err("only release builds are offered over the air".into());
    }
    match split_build(running) {
        // a development image without a build id takes the update (it has nothing to compare)
        None => Ok(Verdict::Newer),
        Some((_, kind)) if kind != new_kind => Err(format!(
            "this is a {kind} build; updates are {new_kind} builds (flash an image instead)"
        )),
        Some((cur, _)) if new > cur => Ok(Verdict::Newer),
        Some(_) => Ok(Verdict::UpToDate),
    }
}

/// The URL of a file of the release.
pub fn url(base: &str, device: &str, version: &str, file: &str) -> String {
    format!("{}/{device}/releases/{version}/{file}", base.trim_end_matches('/'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    /// a newer version exists
    Available,
    UpToDate,
    Downloading,
    /// checking the download (and, last, taunus-flash takes over)
    Verifying,
    Installing,
    Error,
}

/// The one line the daemon answers with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub phase: Phase,
    /// the running build, always
    #[serde(default)]
    pub running: String,
    /// the offered version (Available and after)
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub size: u64,
    /// 0..=100, Downloading and Verifying
    #[serde(default)]
    pub percent: u8,
    #[serde(default)]
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest(device: &str, build: &str) -> String {
        format!(
            r#"{{"format":1,"device":"{device}","channel":"stable","version":"v0.2.0",
            "build":"{build}",
            "released":"x",
            "image":{{"kind":"rootfs","file":"taunus-{device}-rootfs.img.gz","size":10,
            "sha256":"{SUM}",
            "image_sha256":"{SUM}"}}}}"#
        )
    }

    fn signed(text: &str) -> (String, String) {
        let sk = SigningKey::from_bytes(&[7; 32]);
        let b64 = base64::engine::general_purpose::STANDARD;
        (b64.encode(sk.sign(text.as_bytes()).to_bytes()), b64.encode(sk.verifying_key().to_bytes()))
    }

    #[test]
    fn signed_manifest_is_taken() {
        let t = manifest("athena", "20261202-175443-release");
        let (sig, key) = signed(&t);
        let m = verify(t.as_bytes(), &sig, &key).unwrap();
        assert_eq!((m.device.as_str(), m.version.as_str(), m.image.size), ("athena", "v0.2.0", 10));
    }

    #[test]
    fn tampered_or_foreign_is_refused() {
        let t = manifest("athena", "20261202-175443-release");
        let (sig, key) = signed(&t);
        assert!(verify(t.replace("v0.2.0", "v0.3.0").as_bytes(), &sig, &key).is_err());
        let other = base64::engine::general_purpose::STANDARD
            .encode(SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes());
        assert!(verify(t.as_bytes(), &sig, &other).is_err());
        assert!(verify(t.as_bytes(), "AAAA", &key).is_err());
        assert!(verify(t.as_bytes(), &sig, "AAAA").is_err());
    }

    #[test]
    fn signed_but_unsafe_names_are_refused() {
        for bad in ["../../etc/passwd", "a/b", ".hidden", ""] {
            let t = manifest("athena", "20261202-175443-release")
                .replace("taunus-athena-rootfs.img.gz", bad);
            let (sig, key) = signed(&t);
            assert!(verify(t.as_bytes(), &sig, &key).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn rules_for_taking_an_update() {
        let m = |d: &str, b: &str| verify_unchecked(&manifest(d, b));
        let run = "20261201-100000-release";
        assert_eq!(
            judge(&m("athena", "20261202-175443-release"), "athena", run),
            Ok(Verdict::Newer)
        );
        assert_eq!(
            judge(&m("athena", "20261201-100000-release"), "athena", run),
            Ok(Verdict::UpToDate)
        );
        assert_eq!(
            judge(&m("athena", "20261130-100000-release"), "athena", run),
            Ok(Verdict::UpToDate),
            "no downgrade"
        );
        assert!(
            judge(&m("tabs6lite", "20261202-175443-release"), "athena", run).is_err(),
            "another device"
        );
        assert!(
            judge(&m("athena", "20261202-175443-debug"), "athena", run).is_err(),
            "debug is never offered"
        );
        assert!(
            judge(&m("athena", "20261202-175443-release"), "athena", "20261201-100000-debug")
                .is_err(),
            "debug device"
        );
        assert_eq!(
            judge(&m("athena", "20261202-175443-release"), "athena", "unknown"),
            Ok(Verdict::Newer)
        );
        assert!(judge(&m("athena", "garbage"), "athena", run).is_err());
    }

    fn verify_unchecked(t: &str) -> Manifest {
        serde_json::from_str(t).unwrap()
    }

    #[test]
    fn urls_and_status() {
        assert_eq!(
            url("https://u.example/", "rpi4-touch", "v1.0", "f.gz"),
            "https://u.example/rpi4-touch/releases/v1.0/f.gz"
        );
        let s = Status { phase: Phase::Downloading, percent: 40, ..Default::default() };
        let line = serde_json::to_string(&s).unwrap();
        assert!(line.contains(r#""phase":"downloading""#));
        assert_eq!(serde_json::from_str::<Status>(&line).unwrap(), s);
        // a client built before a field existed still reads the line
        assert_eq!(
            serde_json::from_str::<Status>(r#"{"phase":"idle"}"#).unwrap().phase,
            Phase::Idle
        );
    }
}
