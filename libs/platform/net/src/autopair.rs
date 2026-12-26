//! Pairing a remote by itself: a TV has no touch screen to pair its first remote with. While the
//! owner asks for it (no remote or keyboard connected), Bluetooth stays on and looks for devices;
//! an input device (remote, keyboard, game pad) that is not paired and is advertising, which is
//! what one held in pairing mode does, is paired, trusted and connected. Paired remotes reconnect
//! through BlueZ itself.
use crate::dbus::{call, log, log_unless, set_bool};
use crate::objects::{flag, int, text, with_iface};
use crate::{Objects, Prop, BLUEZ};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::blocking::Connection;

/// A device that failed to pair is tried again after this.
const RETRY: Duration = Duration::from_secs(20);

/// Remote, keyboard, mouse, game pad: by BLE appearance, BlueZ's icon, or the classic device class.
pub fn is_input(d: &HashMap<String, Prop>) -> bool {
    let appearance = int(d, "Appearance").unwrap_or(0);
    let remote = (0x0180..=0x01bf).contains(&appearance); // remote control category
    let hid = (0x03c0..=0x03ff).contains(&appearance); // HID category
    let icon = text(d, "Icon").is_some_and(|i| i.starts_with("input-"));
    let class = int(d, "Class").is_some_and(|c| (c >> 8) & 0x1f == 0x05); // major class peripheral
    remote || hid || icon || class
}

/// The device to pair now, if any: an unpaired input device advertising right now (it has an RSSI),
/// not tried in the last [`RETRY`].
pub fn candidate(o: &Objects, tried: &HashMap<String, Instant>, now: Instant) -> Option<String> {
    with_iface(o, "org.bluez.Device1")
        .into_iter()
        .filter(|(p, d)| {
            !flag(d, "Paired")
                && !flag(d, "Blocked")
                && int(d, "RSSI").is_some()
                && is_input(d)
                && tried.get(*p).is_none_or(|t| now.saturating_duration_since(*t) >= RETRY)
        })
        .max_by_key(|(_, d)| int(d, "RSSI").unwrap_or(-200))
        .map(|(p, _)| p.clone())
}

#[derive(Default)]
pub(crate) struct Auto {
    pub on: bool,
    /// discovery started here (so stopped here)
    scanning: bool,
    tried: HashMap<String, Instant>,
}

impl Auto {
    /// After each read of BlueZ: keep the radio looking while on, and return a device to pair
    /// (nothing else may be pairing then).
    pub fn step(&mut self, conn: &Connection, o: &Objects, busy: bool) -> Option<String> {
        let (path, a) = with_iface(o, "org.bluez.Adapter1").into_iter().next()?;
        if !self.on {
            if self.scanning {
                self.scanning = false;
                let done = call(conn, BLUEZ, path, "org.bluez.Adapter1", "StopDiscovery", &());
                log_unless("bt discovery (remote)", &["InProgress"], done);
            }
            return None;
        }
        if !flag(a, "Powered") {
            log(
                "bt power (remote)",
                set_bool(conn, BLUEZ, path, "org.bluez.Adapter1", "Powered", true),
            );
            return None;
        }
        if !flag(a, "Discovering") {
            self.scanning = log(
                "bt discovery (remote)",
                call(conn, BLUEZ, path, "org.bluez.Adapter1", "StartDiscovery", &()),
            )
            .is_some();
        }
        if busy {
            return None;
        }
        let now = Instant::now();
        let dev = candidate(o, &self.tried, now)?;
        eprintln!("taunus-net: pairing the remote {dev}");
        self.tried.insert(dev.clone(), now);
        Some(dev)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(o: &mut Objects, path: &str, ps: &[(&str, Prop)]) {
        o.entry(path.into()).or_default().insert(
            "org.bluez.Device1".into(),
            ps.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        );
    }

    #[test]
    fn picks_an_advertising_unpaired_remote() {
        let mut o = Objects::new();
        let remote = [("Appearance", Prop::Int(0x03c1)), ("RSSI", Prop::Int(-60))];
        dev(&mut o, "/r", &remote);
        dev(&mut o, "/phone", &[("Icon", Prop::Str("phone".into())), ("RSSI", Prop::Int(-40))]);
        dev(&mut o, "/cached", &[("Icon", Prop::Str("input-keyboard".into()))]); // not advertising
        dev(
            &mut o,
            "/paired",
            &[
                ("Appearance", Prop::Int(0x0180)),
                ("RSSI", Prop::Int(-30)),
                ("Paired", Prop::Bool(true)),
            ],
        );
        let now = Instant::now();
        let mut tried = HashMap::new();
        assert_eq!(candidate(&o, &tried, now).as_deref(), Some("/r"));
        tried.insert("/r".to_string(), now);
        assert_eq!(candidate(&o, &tried, now + Duration::from_secs(5)), None);
        assert_eq!(candidate(&o, &tried, now + RETRY).as_deref(), Some("/r"));
        // a classic keyboard (major class peripheral)
        let mut o = Objects::new();
        dev(&mut o, "/kb", &[("Class", Prop::Int(0x002540)), ("RSSI", Prop::Int(-70))]);
        assert_eq!(candidate(&o, &HashMap::new(), now).as_deref(), Some("/kb"));
    }
}
