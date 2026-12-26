//! Hardware buttons and switches, and the input event codes they send.
use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keys {
    /// input device name of the buttons and switches
    pub device: Option<String>,
    pub volume_up: Option<Code>,
    pub volume_down: Option<Code>,
    /// side/power button: toggles screen off/on
    pub power: Option<Code>,
    /// input devices whose events nobody may see: taunus-hwd takes them and drops everything
    #[serde(default)]
    pub ignore: Vec<String>,
    /// switch: 1 = microphone and camera off
    pub mute_switch: Option<Code>,
    /// switch: 1 = camera covered
    pub camera_cover: Option<Code>,
}

/// An input event code (KEY_*, SW_*), written as its name or as a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Code(pub u16);

/// Names the profiles may use (linux/input-event-codes.h).
const CODES: &[(&str, u16)] = &[
    ("KEY_MUTE", 113),
    ("KEY_VOLUMEDOWN", 114),
    ("KEY_VOLUMEUP", 115),
    ("KEY_POWER", 116),
    ("KEY_MICMUTE", 248),
    ("KEY_CAMERA", 212),
    ("SW_LID", 0x00),
    ("SW_TABLET_MODE", 0x01),
    ("SW_HEADPHONE_INSERT", 0x02),
    ("SW_RFKILL_ALL", 0x03),
    ("SW_MICROPHONE_INSERT", 0x04),
    ("SW_DOCK", 0x05),
    ("SW_CAMERA_LENS_COVER", 0x09),
    ("SW_MUTE_DEVICE", 0x0e),
];

impl Code {
    pub fn named(name: &str) -> Option<Code> {
        CODES.iter().find(|(n, _)| *n == name).map(|(_, c)| Code(*c))
    }
}

impl<'de> Deserialize<'de> for Code {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Code, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Num(u16),
            Name(String),
        }
        match Raw::deserialize(d)? {
            Raw::Num(n) => Ok(Code(n)),
            Raw::Name(s) => Code::named(&s)
                .ok_or_else(|| serde::de::Error::custom(format!("unknown input event code {s:?}"))),
        }
    }
}
