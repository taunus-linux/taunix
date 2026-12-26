//! Read iwd and BlueZ, (re)register the agents with them and report what is there.
use super::{Worker, AGENT_PATH, BT_AGENT_PATH};
use crate::dbus::{call, log, log_unless, managed};
use crate::handle::Cmd;
use crate::{bt_state, pairing, station, wifi_state, Event, Objects, BLUEZ, IWD};
use zbus::zvariant::{ObjectPath, OwnedObjectPath};

/// A service that is not running is not an error.
const ABSENT: &[&str] = &["ServiceUnknown", "NameHasNoOwner"];

impl Worker {
    pub(super) fn refresh(&mut self) {
        self.refresh_wifi();
        self.refresh_bluetooth();
    }

    fn refresh_wifi(&mut self) {
        let iwd = log_unless("read iwd", ABSENT, managed(&self.conn, IWD));
        if iwd.is_some() && !self.iwd_registered {
            self.register_iwd_agent();
        }
        self.iwd_registered &= iwd.is_some() || !self.agents;
        let iwd = iwd.unwrap_or_default();
        let mut wifi = wifi_state(&iwd, &self.ordered_networks(&iwd));
        self.attempts.lock().unwrap().apply(&mut wifi);
        (self.events)(Event::Wifi(wifi));
        *self.iwd_objs.lock().unwrap() = iwd;
    }

    fn register_iwd_agent(&mut self) {
        let path = ObjectPath::from_static_str_unchecked(AGENT_PATH);
        let done = call(
            &self.conn,
            IWD,
            "/net/connman/iwd",
            "net.connman.iwd.AgentManager",
            "RegisterAgent",
            &path,
        );
        self.iwd_registered = log("iwd agent", done).is_some();
    }

    fn ordered_networks(&self, iwd: &Objects) -> Vec<(String, i16)> {
        let Some((p, _)) = station(iwd) else { return Vec::new() };
        let ordered =
            call(&self.conn, IWD, p, "net.connman.iwd.Station", "GetOrderedNetworks", &())
                .and_then(|m| m.body().deserialize::<Vec<(OwnedObjectPath, i16)>>());
        let ordered = log("wifi networks", ordered).unwrap_or_default();
        ordered.into_iter().map(|(p, s)| (p.to_string(), s)).collect()
    }

    fn refresh_bluetooth(&mut self) {
        let bt = log_unless("read bluez", ABSENT, managed(&self.conn, BLUEZ));
        if bt.is_some() && !self.bt_registered {
            self.register_bt_agent();
        }
        self.bt_registered &= bt.is_some() || !self.agents;
        self.bt_objs = bt.unwrap_or_default();
        if self.agents {
            pairing::refreshed(&self.conn, &self.pairing, &self.bt_objs);
        }
        if let Some(dev) = self.auto.step(&self.conn, &self.bt_objs, !self.busy.is_empty()) {
            let _ = self.tx.send(Cmd::BtToggle(dev));
        }
        (self.events)(Event::Bluetooth(bt_state(&self.bt_objs, &self.busy)));
    }

    fn register_bt_agent(&mut self) {
        let p = ObjectPath::from_static_str_unchecked(BT_AGENT_PATH);
        let done = call(
            &self.conn,
            BLUEZ,
            "/org/bluez",
            "org.bluez.AgentManager1",
            "RegisterAgent",
            &(&p, "DisplayYesNo"),
        );
        self.bt_registered = log("bt agent", done).is_some();
        if self.bt_registered && self.default_agent {
            self.request_default_agent();
        }
    }

    pub(super) fn request_default_agent(&self) {
        let p = ObjectPath::from_static_str_unchecked(BT_AGENT_PATH);
        let done = call(
            &self.conn,
            BLUEZ,
            "/org/bluez",
            "org.bluez.AgentManager1",
            "RequestDefaultAgent",
            &p,
        );
        log("bt default agent", done);
    }
}
