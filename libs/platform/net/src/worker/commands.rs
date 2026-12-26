//! Run the commands of the [`Net`](crate::Net) handle.
use super::Worker;
use crate::dbus::{call, err_text, log, log_unless, set_bool};
use crate::handle::Cmd;
use crate::objects::with_iface;
use crate::{station, Event, IWD};

impl Worker {
    /// True if the services are to be read again.
    pub(super) fn command(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Refresh => {}
            Cmd::WifiPower(on) => self.wifi_power(on),
            Cmd::WifiScan => self.wifi_scan(),
            Cmd::WifiDisconnect => self.wifi_disconnect(),
            Cmd::WifiConnect(path) => self.wifi_connect(path),
            Cmd::BtPower(on) => self.bt_power(on),
            Cmd::BtDiscover(on) => self.bt_discover(on),
            Cmd::BtToggle(path) => return self.bt_toggle(path),
            Cmd::BtAction(path, action) => return self.bt_action(path, action),
            Cmd::BtDone(path) => self.busy.retain(|p| *p != path),
            Cmd::BtAutoInput(on) => self.auto.on = on,
            Cmd::BtVisible(on, name) => self.bt_visible(on, &name),
        }
        true
    }

    fn wifi_power(&self, on: bool) {
        let iwd = self.iwd_objs.lock().unwrap().clone();
        for (p, _) in with_iface(&iwd, "net.connman.iwd.Device") {
            log(
                "wifi power",
                set_bool(&self.conn, IWD, p, "net.connman.iwd.Device", "Powered", on),
            );
        }
    }

    fn station_path(&self) -> Option<String> {
        station(&self.iwd_objs.lock().unwrap()).map(|(p, _)| p.clone())
    }

    fn wifi_scan(&self) {
        let Some(p) = self.station_path() else { return };
        let done = call(&self.conn, IWD, p.as_str(), "net.connman.iwd.Station", "Scan", &());
        // "busy" while one runs: fine
        log_unless("wifi scan", &["Busy", "InProgress"], done);
    }

    fn wifi_disconnect(&self) {
        let Some(p) = self.station_path() else { return };
        let done = call(&self.conn, IWD, p.as_str(), "net.connman.iwd.Station", "Disconnect", &());
        log("wifi disconnect", done);
    }

    /// Runs while the agent may ask for a passphrase: never on the worker thread.
    fn wifi_connect(&self, path: String) {
        let (c, ev, t, tried) =
            (self.conn.clone(), self.events.clone(), self.tx.clone(), self.attempts.clone());
        tried.lock().unwrap().start(&path);
        std::thread::spawn(move || {
            let r = call(&c, IWD, &path, "net.connman.iwd.Network", "Connect", &());
            let error = r.as_ref().err().map(|e| match e {
                zbus::Error::MethodError(name, ..) => name.to_string(),
                e => e.to_string(),
            });
            tried.lock().unwrap().done(&path, error.as_deref());
            ev(Event::WifiConnected(r.err().map(err_text)));
            let _ = t.send(Cmd::Refresh);
        });
    }
}
