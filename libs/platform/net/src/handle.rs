//! The caller's side of the worker: the [`Net`] handle, its commands and the events back.
use crate::pairing::{self, PairRequest};
use crate::{Bluetooth, Wifi};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// Where the answer to an open passphrase question goes.
pub(crate) type PasswordSlot = Arc<Mutex<Option<async_channel::Sender<Option<String>>>>>;

/// What the worker reports.
#[derive(Clone, Debug)]
pub enum Event {
    Wifi(Wifi),
    Bluetooth(Bluetooth),
    /// iwd needs a passphrase for this network (answer with `Net::answer`); None = request
    /// withdrawn
    AskPassword(Option<String>),
    /// a Wi-Fi connect finished: None = ok, Some(error message)
    WifiConnected(Option<String>),
    /// a Bluetooth connect/pair/disconnect finished
    BluetoothDone(Option<String>),
    /// a device asks to pair (answer with `Net::answer_pair`); None = the question is over
    AskPair(Option<PairRequest>),
}

pub(crate) enum Cmd {
    Refresh,
    WifiPower(bool),
    WifiScan,
    WifiConnect(String),
    WifiDisconnect,
    BtPower(bool),
    BtDiscover(bool),
    BtToggle(String),
    BtAction(String, BtAction),
    BtDone(String),
    BtVisible(bool, String),
    BtAutoInput(bool),
}

/// What to do with a Bluetooth device (the options of its row).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BtAction {
    Connect,
    Disconnect,
    /// pair, trust, connect
    Pair,
    /// remove the pairing: it has to be paired again
    Forget,
}

impl BtAction {
    /// "connect", "disconnect", "pair" or "forget"; None for anything else.
    pub fn parse(s: &str) -> Option<BtAction> {
        Some(match s {
            "connect" => BtAction::Connect,
            "disconnect" => BtAction::Disconnect,
            "pair" => BtAction::Pair,
            "forget" => BtAction::Forget,
            _ => return None,
        })
    }

    /// Tapping the row: connected → disconnect, paired → connect, else pair.
    pub(crate) fn toggle(paired: bool, connected: bool) -> BtAction {
        if connected {
            BtAction::Disconnect
        } else if paired {
            BtAction::Connect
        } else {
            BtAction::Pair
        }
    }
}

/// Handle to the worker. Cheap to clone; all calls return immediately.
#[derive(Clone)]
pub struct Net {
    pub(crate) tx: mpsc::Sender<Cmd>,
    pub(crate) pending: PasswordSlot,
    pub(crate) pairing: pairing::Shared,
}

impl Net {
    pub fn refresh(&self) {
        let _ = self.tx.send(Cmd::Refresh);
    }
    pub fn wifi_power(&self, on: bool) {
        let _ = self.tx.send(Cmd::WifiPower(on));
    }
    pub fn wifi_scan(&self) {
        let _ = self.tx.send(Cmd::WifiScan);
    }
    pub fn wifi_connect(&self, path: &str) {
        let _ = self.tx.send(Cmd::WifiConnect(path.into()));
    }
    pub fn wifi_disconnect(&self) {
        let _ = self.tx.send(Cmd::WifiDisconnect);
    }
    /// Answer a pending passphrase request (None = cancel).
    pub fn answer(&self, password: Option<String>) {
        if let Some(tx) = self.pending.lock().unwrap().take() {
            let _ = tx.try_send(password);
        }
    }
    pub fn bt_power(&self, on: bool) {
        let _ = self.tx.send(Cmd::BtPower(on));
    }
    pub fn bt_discover(&self, on: bool) {
        let _ = self.tx.send(Cmd::BtDiscover(on));
    }
    /// Connected → disconnect, paired → connect, else pair + trust + connect.
    pub fn bt_toggle(&self, path: &str) {
        let _ = self.tx.send(Cmd::BtToggle(path.into()));
    }
    /// One of the row's options.
    pub fn bt_action(&self, path: &str, action: BtAction) {
        let _ = self.tx.send(Cmd::BtAction(path.into(), action));
    }
    /// Let others find this device, as `name`, and ask to pair (BlueZ ends it after a few minutes).
    pub fn bt_visible(&self, on: bool, name: &str) {
        let _ = self.tx.send(Cmd::BtVisible(on, name.into()));
    }
    /// Pair a remote or keyboard held in pairing mode by itself, for as long as this is on
    /// ([`autopair`]).
    pub fn bt_auto_input(&self, on: bool) {
        let _ = self.tx.send(Cmd::BtAutoInput(on));
    }
    pub fn answer_pair(&self, yes: bool) {
        self.pairing.lock().unwrap().answer(yes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tapping_a_device() {
        assert_eq!(BtAction::toggle(true, true), BtAction::Disconnect);
        assert_eq!(BtAction::toggle(true, false), BtAction::Connect);
        assert_eq!(BtAction::toggle(false, false), BtAction::Pair);
        assert_eq!(BtAction::parse("forget"), Some(BtAction::Forget));
        assert_eq!(BtAction::parse("x"), None);
    }
}
