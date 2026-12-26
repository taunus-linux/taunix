//! One-off reading and switching of the Wi-Fi and Bluetooth radios, for callers that do not watch
//! them (the worker in lib.rs does that for UIs).
use crate::dbus::{managed, set_bool};
use crate::objects::{flag, with_iface};
use crate::{BLUEZ, IWD};
use zbus::blocking::Connection;

/// Which radio to read or switch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Radio {
    Wifi,
    Bluetooth,
}

impl Radio {
    fn bus(self) -> (&'static str, &'static str) {
        match self {
            Radio::Wifi => (IWD, "net.connman.iwd.Device"),
            Radio::Bluetooth => (BLUEZ, "org.bluez.Adapter1"),
        }
    }
}

/// (object path, powered) of every device of this kind.
fn devices(conn: &Connection, radio: Radio) -> Result<Vec<(String, bool)>, String> {
    let (service, iface) = radio.bus();
    let objects = managed(conn, service).map_err(|e| format!("{service}: {e}"))?;
    let found: Vec<_> = with_iface(&objects, iface)
        .into_iter()
        .map(|(path, p)| (path.clone(), flag(p, "Powered")))
        .collect();
    if found.is_empty() {
        return Err(format!("no {radio:?} hardware"));
    }
    Ok(found)
}

/// Whether any device of this kind is powered. Err: no system bus, service or hardware.
pub fn powered(radio: Radio) -> Result<bool, String> {
    let conn = Connection::system().map_err(|e| e.to_string())?;
    Ok(devices(&conn, radio)?.iter().any(|(_, on)| *on))
}

/// Switch every device of this kind. Err: as [`powered`], or a device refused.
pub fn set_powered(radio: Radio, on: bool) -> Result<(), String> {
    let conn = Connection::system().map_err(|e| e.to_string())?;
    let (service, iface) = radio.bus();
    for (path, _) in devices(&conn, radio)? {
        set_bool(&conn, service, &path, iface, "Powered", on)
            .map_err(|e| format!("{radio:?}: {e}"))?;
    }
    Ok(())
}
