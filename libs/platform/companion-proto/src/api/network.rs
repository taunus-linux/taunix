//! wifi.* and bt.*. Their on/off switches are the settings `wifi` and `bluetooth`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Network {
    pub ssid: String,
    /// "open", "psk", "8021x", "wep"
    pub security: String,
    #[serde(default)]
    pub connected: bool,
    #[serde(default)]
    pub connecting: bool,
    /// saved on the device: joins without a password
    #[serde(default)]
    pub known: bool,
    /// signal strength
    pub dbm: i32,
}

/// `wifi.status` and `wifi.scan` result, event `wifi.state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WifiState {
    pub available: bool,
    pub powered: bool,
    pub scanning: bool,
    pub connected: Option<String>,
    /// strongest first
    pub networks: Vec<Network>,
    /// why the last `wifi.join` failed
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `wifi.join`. Answers at once; the outcome comes with `wifi.state`. A companion that joins
/// another network must come back within 60 s or the device returns to the old one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Join {
    pub ssid: String,
    /// not needed for open or known networks
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BtDevice {
    pub id: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    /// BlueZ icon name ("audio-headset", "input-keyboard", ..)
    pub icon: String,
    #[serde(default)]
    pub busy: bool,
}

/// A device asks to pair; answer with `bt.pair_answer`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BtAsk {
    pub name: String,
    /// the six digits both sides show
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// `bt.status` result, event `bt.state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BtState {
    pub available: bool,
    pub powered: bool,
    pub discovering: bool,
    /// others can find the device and ask to pair
    pub visible: bool,
    pub devices: Vec<BtDevice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<BtAsk>,
}

/// `bt.discover` and `bt.visible`; `bt.pair_answer` (on = yes).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Switch {
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BtVerb {
    Connect,
    Disconnect,
    Pair,
    Forget,
}

/// `bt.action`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BtAction {
    pub id: String,
    pub action: BtVerb,
}
