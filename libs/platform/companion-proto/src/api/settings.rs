//! status, subscribe, settings.*, flow.*, developer.*, system.*, update.*.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `status` result.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub name: String,
    /// the hardware ("Echo Show 8 (2nd gen)")
    pub model: String,
    pub build: String,
    pub addresses: Vec<String>,
    /// bytes
    pub storage_free: u64,
    pub storage_total: u64,
    pub wifi: Option<String>,
    pub passcode: bool,
    pub developer: bool,
}

/// `subscribe`: the state events to send from now on (replaces the earlier list): "settings",
/// "wifi", "bt", "accounts", "speech", "update", "audio". The current state of each comes at once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Subscribe {
    pub topics: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Bool,
    /// `min`, `max`, or one of `choices`
    Int,
    /// one of `choices`
    Choice,
    /// "HH:MM"
    Time,
    /// `{"lat":..,"lon":..,"name":".."}` or null
    Location,
    /// a list of strings out of `choices`
    List,
    /// also a kind this app does not know
    #[serde(other)]
    Text,
}

/// Whether the app writes at once, asks first, or the passcode is entered on the device
/// (`flow.open`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    #[default]
    D,
    C,
    L,
}

/// One entry of `settings.schema`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingInfo {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    /// to turn on or set
    #[serde(default)]
    pub tier: Tier,
    /// to turn off, when it differs
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_off: Option<Tier>,
    /// for tier L: the `flow.open` that makes the change
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<Flow>,
    /// false: stored but without effect on this device; shown disabled
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Value>,
    pub value: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Schema {
    pub settings: Vec<SettingInfo>,
}

/// `settings.get`: empty = all.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Get {
    #[serde(default)]
    pub names: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Values {
    pub values: serde_json::Map<String, Value>,
}

/// `settings.set` parameters and event `settings.changed`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub name: String,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flow {
    /// Settings > Security: set or change the passcode
    Passcode,
    FactoryReset,
    /// developer mode on
    Developer,
    /// rooted debugging on
    Rooted,
    /// the browser's app lock off
    BrowserUnlock,
    /// skip the passcode after the always-on display
    AodNoLock,
    /// add a Google account on the device
    Google,
}

/// `flow.open` and `flow.cancel`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenFlow {
    pub flow: Flow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowResult {
    Done,
    Cancelled,
    Timeout,
    Failed,
}

/// Event `flow.done`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlowDone {
    pub flow: Flow,
    pub result: FlowResult,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Computer {
    /// its public key, hex
    pub key: String,
    pub name: String,
}

/// `developer.computers` result.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Computers {
    pub computers: Vec<Computer>,
}

/// `developer.remove_computer`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComputerKey {
    pub key: String,
}

/// `system.open`: show a web page or a file of the home folder on the device (one of the two).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Open {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// `update.status` / `.check` / `.install` result and event `update.state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateState {
    /// "idle", "checking", "downloading", "ready", "installing", "error"
    pub phase: String,
    /// the update there is, if any
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
