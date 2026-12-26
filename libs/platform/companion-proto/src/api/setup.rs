//! `setup.*`: a new device set up from the phone (docs/COMPANION.md 1.5). Only the setup role calls
//! these.
use serde::{Deserialize, Serialize};

/// Who walks through Setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lead {
    /// the device's own screens; the phone is its remote and keyboard
    #[default]
    Device,
    /// the phone has the steps; the device says so and shows the passcode window
    Phone,
}

/// `setup.lead`: who leads Setup. Without `lead` only the answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LeadParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<Lead>,
}

/// `setup.lead` result. The device takes the lead back by itself ("Set up here instead"), so the
/// app asks again now and then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadState {
    pub lead: Lead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Do {
    /// open the window for the first passcode on the device
    Open,
    /// press a key in it
    Key,
    /// close it without a passcode
    Close,
    /// only report
    State,
}

/// `setup.passcode`. The device draws the pad and checks the code; the phone only presses keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PasscodeParams {
    #[serde(rename = "do")]
    pub action: Do,
    /// for `key`: a digit, `back` or `ok`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// `setup.passcode` result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PasscodeState {
    /// the device has a passcode
    pub set: bool,
    /// the window is open on the device
    pub open: bool,
}

/// Keys of `setup.passcode` (and of authd's window): a digit, `back` or `ok`.
pub fn is_pad_key(key: &str) -> bool {
    matches!(key, "back" | "ok") || (key.len() == 1 && key.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire() {
        let p: PasscodeParams = serde_json::from_str(r#"{"do":"key","key":"7"}"#).unwrap();
        assert_eq!((p.action, p.key.as_deref()), (Do::Key, Some("7")));
        assert_eq!(
            serde_json::to_string(&LeadParams { lead: Some(Lead::Phone) }).unwrap(),
            r#"{"lead":"phone"}"#
        );
        assert_eq!(serde_json::from_str::<LeadParams>("{}").unwrap().lead, None);
        assert!(["0", "9", "back", "ok"].iter().all(|k| is_pad_key(k)));
        assert!(!["10", "", "x", "OK", "-1"].iter().any(|k| is_pad_key(k)));
    }
}
