//! The Bluetooth commands. Actions on a device block, so each runs on its own thread.
use super::Worker;
use crate::dbus::{call, err_text, log, log_unless, set_bool};
use crate::handle::{BtAction, Cmd};
use crate::objects::{flag, props, with_iface};
use crate::{bt_state, pairing, Event, Prop, BLUEZ};
use std::collections::HashMap;
use zbus::blocking::Connection;

impl Worker {
    /// The first adapter's path and properties.
    fn adapter(&self) -> Option<(&String, &HashMap<String, Prop>)> {
        with_iface(&self.bt_objs, "org.bluez.Adapter1").into_iter().next()
    }

    pub(super) fn bt_power(&self, on: bool) {
        let Some((p, _)) = self.adapter() else { return };
        let p = p.as_str();
        log("bt power", set_bool(&self.conn, BLUEZ, p, "org.bluez.Adapter1", "Powered", on));
    }

    pub(super) fn bt_discover(&self, on: bool) {
        let Some((p, a)) = self.adapter() else { return };
        if !flag(a, "Powered") || flag(a, "Discovering") == on {
            return;
        }
        let method = if on { "StartDiscovery" } else { "StopDiscovery" };
        let done = call(&self.conn, BLUEZ, p.as_str(), "org.bluez.Adapter1", method, &());
        log_unless("bt discovery", &["InProgress"], done);
    }

    /// False (nothing to read again) for an unknown device.
    pub(super) fn bt_toggle(&self, path: String) -> bool {
        let Some(d) = props(&self.bt_objs, &path, "org.bluez.Device1") else { return false };
        let action = BtAction::toggle(flag(d, "Paired"), flag(d, "Connected"));
        let _ = self.tx.send(Cmd::BtAction(path, action));
        true
    }

    /// False (nothing to read again) if it cannot start or one is running for this device.
    pub(super) fn bt_action(&mut self, path: String, action: BtAction) -> bool {
        if props(&self.bt_objs, &path, "org.bluez.Device1").is_none() {
            return false;
        }
        let Some(adapter_path) = self.adapter().map(|(p, _)| p.clone()) else { return false };
        if self.busy.contains(&path) {
            return false;
        }
        self.busy.push(path.clone());
        (self.events)(Event::Bluetooth(bt_state(&self.bt_objs, &self.busy)));
        let (c, ev, t, pairing) =
            (self.conn.clone(), self.events.clone(), self.tx.clone(), self.pairing.clone());
        std::thread::spawn(move || {
            let r = run_action(&c, &pairing, &adapter_path, &path, action);
            ev(Event::BluetoothDone(r.err().map(err_text)));
            let _ = t.send(Cmd::BtDone(path));
        });
        true
    }

    pub(super) fn bt_visible(&self, on: bool, name: &str) {
        if !self.agents {
            return;
        }
        // who made the device visible answers who then asks to pair
        if on {
            self.request_default_agent();
        }
        pairing::set_visible(&self.conn, &self.pairing, &self.bt_objs, on, name);
    }
}

fn run_action(
    c: &Connection,
    pairing: &pairing::Shared,
    adapter_path: &str,
    path: &str,
    action: BtAction,
) -> zbus::Result<()> {
    let dev = |m: &str| call(c, BLUEZ, path, "org.bluez.Device1", m, &()).map(|_| ());
    match action {
        BtAction::Disconnect => dev("Disconnect"),
        BtAction::Connect => dev("Connect"),
        BtAction::Pair => {
            // the agent says yes to this device only while this runs
            pairing.lock().unwrap().outgoing = Some(path.into());
            let r = dev("Pair");
            pairing.lock().unwrap().outgoing = None;
            r.and_then(|_| {
                let trusted = set_bool(c, BLUEZ, path, "org.bluez.Device1", "Trusted", true);
                log("bt trust", trusted);
                dev("Connect")
            })
        }
        BtAction::Forget => {
            zbus::zvariant::ObjectPath::try_from(path).map_err(zbus::Error::from).and_then(|p| {
                call(c, BLUEZ, adapter_path, "org.bluez.Adapter1", "RemoveDevice", &(p,))
                    .map(|_| ())
            })
        }
    }
}
