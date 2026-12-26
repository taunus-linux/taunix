//! What Settings and the shell show: built from the object trees of iwd and BlueZ.
use crate::objects::{flag, int, props, text, with_iface};
use crate::{Objects, Prop, Status};
use std::collections::HashMap;

/// A Wi-Fi network in reach.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub path: String,
    pub name: String,
    /// "open", "psk", "8021x", ...
    pub kind: String,
    /// joined (not just being joined)
    pub connected: bool,
    pub known: bool,
    /// of a network being joined, joined, or that the user tried in vain
    pub status: Option<Status>,
    /// signal in dBm (iwd gives 100 * dBm)
    pub dbm: f32,
}

/// The station's view; `available` is false without Wi-Fi hardware or iwd.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    pub available: bool,
    pub powered: bool,
    pub scanning: bool,
    /// a network is being joined
    pub connecting: bool,
    pub connected: Option<String>,
    /// strongest first (iwd's order)
    pub networks: Vec<Network>,
}

/// A Bluetooth device BlueZ knows of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    /// BlueZ icon name ("audio-headset", ...), "bluetooth" if unknown
    pub icon: String,
    pub rssi: i64,
    /// a connect/pair/disconnect is running
    pub busy: bool,
}

/// The first adapter's view; `available` is false without an adapter or BlueZ.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bluetooth {
    pub available: bool,
    pub powered: bool,
    pub discovering: bool,
    /// others can find this device and ask to pair
    pub visible: bool,
    pub devices: Vec<Device>,
}

impl Bluetooth {
    /// The name of the first connected device.
    pub fn connected_name(&self) -> Option<&str> {
        self.devices.iter().find(|d| d.connected).map(|d| d.name.as_str())
    }
}

/// The first station (object path, properties); None without one.
pub fn station(o: &Objects) -> Option<(&String, &HashMap<String, Prop>)> {
    with_iface(o, "net.connman.iwd.Station").into_iter().next()
}

/// Wi-Fi as `o` (iwd's objects) has it. `ordered`: network paths with their strength in 100 * dBm.
pub fn wifi_state(o: &Objects, ordered: &[(String, i16)]) -> Wifi {
    let devs = with_iface(o, "net.connman.iwd.Device");
    let st = station(o);
    // ConnectedNetwork (and the network's Connected) are set as soon as joining starts: the state
    // tells which
    let state = st.and_then(|(_, s)| text(s, "State")).unwrap_or("");
    let current = st.and_then(|(_, s)| text(s, "ConnectedNetwork"));
    let joined = current.filter(|_| matches!(state, "connected" | "roaming"));
    let joining = current.filter(|_| state == "connecting");
    let connected = joined
        .and_then(|n| props(o, n, "net.connman.iwd.Network"))
        .and_then(|n| text(n, "Name"))
        .map(String::from);
    let networks = ordered
        .iter()
        .map(|(path, strength)| {
            let n = props(o, path, "net.connman.iwd.Network");
            let get = |k| n.and_then(|n| text(n, k)).unwrap_or("");
            Network {
                path: path.clone(),
                name: n.and_then(|n| text(n, "Name")).unwrap_or("?").to_string(),
                kind: get("Type").to_string(),
                connected: joined == Some(path.as_str()),
                status: if joined == Some(path.as_str()) {
                    Some(Status::Connected)
                } else {
                    (joining == Some(path.as_str())).then_some(Status::Connecting)
                },
                known: n.is_some_and(|n| n.contains_key("KnownNetwork")),
                dbm: *strength as f32 / 100.0,
            }
        })
        .collect();
    Wifi {
        available: !devs.is_empty(),
        powered: devs.first().is_some_and(|d| flag(d.1, "Powered")),
        scanning: st.is_some_and(|s| flag(s.1, "Scanning")),
        connecting: state == "connecting",
        connected,
        networks,
    }
}

/// Bluetooth as `o` (BlueZ's objects) has it. `busy`: paths of devices with a running action.
/// Nameless unpaired devices are left out; connected, then paired, then strongest come first.
pub fn bt_state(o: &Objects, busy: &[String]) -> Bluetooth {
    let ad = with_iface(o, "org.bluez.Adapter1").into_iter().next();
    let mut devices: Vec<Device> = with_iface(o, "org.bluez.Device1")
        .into_iter()
        .filter(|(_, d)| text(d, "Name").is_some() || flag(d, "Paired"))
        .map(|(p, d)| Device {
            path: p.clone(),
            name: text(d, "Alias")
                .or(text(d, "Name"))
                .or(text(d, "Address"))
                .unwrap_or("?")
                .to_string(),
            paired: flag(d, "Paired"),
            connected: flag(d, "Connected"),
            icon: text(d, "Icon").unwrap_or("bluetooth").to_string(),
            rssi: int(d, "RSSI").unwrap_or(-200),
            busy: busy.contains(p),
        })
        .collect();
    devices.sort_by(|a, b| {
        (!a.connected, !a.paired, -a.rssi, a.name.to_lowercase()).cmp(&(
            !b.connected,
            !b.paired,
            -b.rssi,
            b.name.to_lowercase(),
        ))
    });
    Bluetooth {
        available: ad.is_some(),
        powered: ad.is_some_and(|a| flag(a.1, "Powered")),
        discovering: ad.is_some_and(|a| flag(a.1, "Discovering")),
        visible: ad.is_some_and(|a| flag(a.1, "Discoverable")),
        devices,
    }
}

#[cfg(test)]
mod tests;
