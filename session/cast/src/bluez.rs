//! BlueZ over the system bus: the objects (as a snapshot), the phone's volume, the player's
//! buttons, and a nudge whenever BlueZ says something changed.
use crate::phone::{Objects, Val, PLAYER, TRANSPORT};
use std::collections::HashMap;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const BLUEZ: &str = "org.bluez";

fn val(v: &Value) -> Val {
    match v {
        Value::Bool(b) => Val::Bool(*b),
        Value::Str(s) => Val::Str(s.to_string()),
        Value::ObjectPath(p) => Val::Str(p.to_string()),
        Value::U8(i) => Val::Int(*i as i64),
        Value::I16(i) => Val::Int(*i as i64),
        Value::U16(i) => Val::Int(*i as i64),
        Value::I32(i) => Val::Int(*i as i64),
        Value::U32(i) => Val::Int(*i as i64),
        Value::I64(i) => Val::Int(*i),
        Value::U64(i) => Val::Int(*i as i64),
        Value::Value(inner) => val(inner),
        Value::Array(a) if a.element_signature() == "y" => {
            Val::Bytes(a.iter().filter_map(|b| u8::try_from(b).ok()).collect())
        }
        Value::Dict(d) => Val::Dict(
            d.iter()
                .filter_map(|(k, v)| match k {
                    Value::Str(k) => Some((k.to_string(), val(v))),
                    _ => None,
                })
                .collect(),
        ),
        _ => Val::Other,
    }
}

/// Every object of BlueZ's, with the interfaces this cares about.
pub fn snapshot(c: &Connection) -> zbus::Result<Objects> {
    type Managed = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;
    let reply = c.call_method(
        Some(BLUEZ),
        "/",
        Some("org.freedesktop.DBus.ObjectManager"),
        "GetManagedObjects",
        &(),
    )?;
    let managed: Managed = reply.body().deserialize()?;
    Ok(managed
        .into_iter()
        .map(|(path, ifs)| {
            let ifs = ifs
                .into_iter()
                .map(|(iface, props)| {
                    (iface, props.iter().map(|(k, v)| (k.clone(), val(v))).collect())
                })
                .collect();
            (path.to_string(), ifs)
        })
        .collect())
}

/// The phone's volume slider (AVRCP absolute volume).
pub fn set_volume(c: &Connection, transport: &str, v: u16) -> zbus::Result<()> {
    let value = Value::U16(v.min(127));
    c.call_method(
        Some(BLUEZ),
        transport,
        Some("org.freedesktop.DBus.Properties"),
        "Set",
        &(TRANSPORT, "Volume", value),
    )?;
    Ok(())
}

/// A button on the phone's player: "play" | "pause" | "next" | "previous".
pub fn control(c: &Connection, player: &str, what: &str) -> zbus::Result<()> {
    let method = match what {
        "play" => "Play",
        "pause" => "Pause",
        "next" => "Next",
        "previous" => "Previous",
        other => return Err(zbus::Error::Failure(format!("unknown control {other}"))),
    };
    c.call_method(Some(BLUEZ), player, Some(PLAYER), method, &())?;
    Ok(())
}

/// A thread that watches until its work ends; why it failed is logged.
fn spawn_watcher(what: &'static str, work: impl FnOnce() -> zbus::Result<()> + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(e) = work() {
            eprintln!("taunus-castd: bluetooth: watching {what}: {e}");
        }
    });
}

/// Calls `nudge` on every signal from BlueZ and when BlueZ (re)starts, from two threads.
pub fn watch(
    c: &Connection,
    nudge: impl Fn() -> bool + Send + Clone + 'static,
) -> zbus::Result<()> {
    let (c1, n1) = (c.clone(), nudge.clone());
    spawn_watcher("signals", move || {
        let rule =
            zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(BLUEZ)?.build();
        for _ in zbus::blocking::MessageIterator::for_match_rule(rule, &c1, Some(64))? {
            if !n1() {
                break;
            }
        }
        Ok(())
    });
    let c2 = c.clone();
    spawn_watcher("the service", move || {
        let dbus = zbus::blocking::fdo::DBusProxy::new(&c2)?;
        for sig in dbus.receive_name_owner_changed()? {
            if sig.args().is_ok_and(|a| a.name.as_str() == BLUEZ) && !nudge() {
                break;
            }
        }
        Ok(())
    });
    Ok(())
}
