//! accounts.* and speech.*: the shapes of taunus-accountsd and taunus-voice. Secrets go in, never
//! out.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    pub color: String,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: u64,
    /// icloud, google, microsoft, caldav, ics, homeassistant, claude, ollama
    pub kind: String,
    pub name: String,
    pub url: String,
    pub user: String,
    pub model: String,
    pub calendars: Vec<Calendar>,
    /// empty: fine, else the last error
    pub status: String,
    pub synced_ms: i64,
    /// "calendar", "home", "assistant"
    pub services: Vec<String>,
}

/// A sign-in in progress (`stage`: starting, code, browser, finishing, done, error).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Login {
    pub kind: String,
    pub stage: String,
    pub url: Option<String>,
    pub code: Option<String>,
    pub until: Option<i64>,
    pub error: Option<String>,
}

/// `accounts.list` result and event `accounts.state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accounts {
    pub accounts: Vec<Account>,
    pub login: Option<Login>,
    pub syncing: bool,
    pub microsoft_ready: bool,
}

/// `accounts.add`; which fields a kind needs is as in Settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewAccount {
    pub kind: String,
    pub name: String,
    pub url: String,
    pub user: String,
    /// password, token or API key
    pub secret: String,
    pub model: String,
}

/// `accounts.add` result and `accounts.remove` parameters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountId {
    pub id: u64,
}

/// `accounts.calendar`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalendarSwitch {
    pub account: u64,
    pub cal: String,
    pub on: bool,
}

/// `accounts.model`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountModel {
    pub account: u64,
    pub model: String,
}

/// `accounts.login`: "microsoft" or "cancel" (progress in `accounts.state`; Google is the flow
/// `google`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoginRequest {
    pub provider: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechModel {
    pub code: String,
    /// in the language itself
    pub name: String,
    pub mb: u32,
    pub installed: bool,
    pub active: bool,
    /// downloading: how far; -1 when not
    pub percent: i64,
    pub error: String,
}

/// `speech.list` result and event `speech.state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Speech {
    /// how many languages may be in use at once
    pub max: u32,
    /// answers are read out
    pub speak: bool,
    pub models: Vec<SpeechModel>,
}

/// `speech.download`, `.cancel`, `.remove`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Language {
    pub code: String,
}

/// `speech.use`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UseLanguage {
    pub code: String,
    pub on: bool,
}
