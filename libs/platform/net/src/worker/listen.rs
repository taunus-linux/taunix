//! Signals from either service, and their (re)appearance, ask for a refresh.
use crate::dbus::log;
use crate::handle::Cmd;
use crate::{BLUEZ, IWD};
use std::sync::mpsc;
use zbus::blocking::Connection;

pub(super) fn start(conn: &Connection, tx: &mpsc::Sender<Cmd>) {
    for svc in [IWD, BLUEZ] {
        let (c, t) = (conn.clone(), tx.clone());
        std::thread::spawn(move || log("signals", signals(svc, &c, &t)));
    }
    let (c, t) = (conn.clone(), tx.clone());
    std::thread::spawn(move || log("name owner signals", owners(&c, &t)));
}

fn signals(svc: &str, c: &Connection, t: &mpsc::Sender<Cmd>) -> zbus::Result<()> {
    let rule =
        zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(svc)?.build();
    for _ in zbus::blocking::MessageIterator::for_match_rule(rule, c, Some(64))? {
        if t.send(Cmd::Refresh).is_err() {
            break;
        }
    }
    Ok(())
}

fn owners(c: &Connection, t: &mpsc::Sender<Cmd>) -> zbus::Result<()> {
    let dbus = zbus::blocking::fdo::DBusProxy::new(c)?;
    for sig in dbus.receive_name_owner_changed()? {
        let Some(a) = log("name owner signal", sig.args()) else { continue };
        if a.name.as_str() == IWD || a.name.as_str() == BLUEZ {
            let _ = t.send(Cmd::Refresh);
        }
    }
    Ok(())
}
