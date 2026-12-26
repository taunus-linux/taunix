//! remote.*, audio.*, and what the device says about its input.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Ok,
    Back,
    Home,
    Recents,
    PlayPause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyAction {
    Down,
    Up,
}

/// `remote.key`. The device repeats while a key is down and releases it when the phone disconnects.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyPress {
    pub key: Key,
    pub action: KeyAction,
}

/// The longest `remote.text` (characters).
pub const MAX_TEXT: usize = 4096;

/// `remote.text`: typed at the cursor of the focused field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
}

/// `remote.edit`: first delete this many characters before the cursor, then Enter if asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    #[serde(default)]
    pub delete: u32,
    #[serde(default)]
    pub enter: bool,
}

/// `remote.pointer` and `remote.scroll`: relative, in device pixels (scroll: positive dy moves down
/// the page).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub dx: f32,
    pub dy: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    #[default]
    Text,
    Password,
    Url,
}

/// Event `input.focus`: a text field has (or lost) the focus.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InputFocus {
    pub active: bool,
    #[serde(default)]
    pub kind: FieldKind,
    /// what is in the field, when the app tells (never for passwords)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Event `input.pointer`: the app in front is used with a pointer (show the touchpad).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InputPointer {
    pub active: bool,
}

/// `audio.get` result and event `audio.changed`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Audio {
    /// 0..100
    pub volume: u8,
    pub mute: bool,
}

/// `audio.set`; the result is [`Audio`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AudioSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mute: Option<bool>,
}
