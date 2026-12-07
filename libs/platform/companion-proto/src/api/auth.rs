//! code.*, pair.request, unpair, phones.*; events `role` and `pair.failed`.
use crate::role::Role;
use serde::{Deserialize, Serialize};

/// `code.start` result: the device shows a code for this many seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CodeStarted {
    pub expires: u32,
}

/// `code.pake` parameters and result: a SPAKE2 message, base64 (standard, padded).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PakeMsg {
    pub msg: String,
}

/// `code.confirm` parameters (the phone's MAC) and result (the device's MAC), base64.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Confirm {
    pub mac: String,
}

/// `pair.request`: the name the device asks about and lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairRequest {
    pub name: String,
}

/// Event `role`: after the hello of a known phone, after every change of role, and again when something in it
/// changes (a new wallpaper, another language).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoleInfo {
    pub role: Role,
    /// the device: SHA-256 of its certificate, hex
    pub id: String,
    #[serde(default)]
    pub build: String,
    /// "en", "de"
    #[serde(default)]
    pub lang: String,
    /// the wallpaper's id. Bit 63: a picture, bit 62: a plain colour; else the renderer's seed
    #[serde(default)]
    pub seed: u64,
    /// the palette's hue (0..1): what `taunus_wallpaper::scheme` makes the colours from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue: Option<f32>,
    /// "Poppins" or "Inter"
    #[serde(default)]
    pub font: String,
    /// companions: where to reach the device over Wi-Fi
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// Event `pair.failed`; `reason`: "declined", "timeout", "busy", "no_passcode", "failed".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairFailed {
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Phone {
    /// SHA-256 of the phone's certificate, hex
    pub id: String,
    pub name: String,
    pub role: Role,
    /// seconds since 1970
    pub added: u64,
    pub last_seen: u64,
    pub connected: bool,
    /// the one asking
    #[serde(default)]
    pub this: bool,
}

/// `phones.list` result.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Phones {
    pub phones: Vec<Phone>,
}

/// `phones.remove`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhoneId {
    pub id: String,
}
