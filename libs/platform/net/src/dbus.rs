//! Small helpers over the system bus.
use crate::{objects, Objects};
use zbus::blocking::Connection;

pub(crate) fn managed(conn: &Connection, service: &str) -> zbus::Result<Objects> {
    let om = zbus::blocking::fdo::ObjectManagerProxy::builder(conn)
        .destination(service)?
        .path("/")?
        .build()?;
    Ok(om
        .get_managed_objects()?
        .into_iter()
        .map(|(p, ifs)| {
            let ifs = ifs
                .into_iter()
                .map(|(i, ps)| {
                    (
                        i.to_string(),
                        ps.iter().map(|(k, v)| (k.clone(), objects::from_value(v))).collect(),
                    )
                })
                .collect();
            (p.to_string(), ifs)
        })
        .collect())
}

pub(crate) fn call(
    conn: &Connection,
    service: &str,
    path: &str,
    iface: &str,
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> zbus::Result<zbus::Message> {
    conn.call_method(Some(service), path, Some(iface), method, body)
}

pub(crate) fn set_bool(
    conn: &Connection,
    service: &str,
    path: &str,
    iface: &str,
    name: &str,
    v: bool,
) -> zbus::Result<()> {
    call(
        conn,
        service,
        path,
        "org.freedesktop.DBus.Properties",
        "Set",
        &(iface, name, zbus::zvariant::Value::from(v)),
    )
    .map(|_| ())
}

pub(crate) fn log<T>(what: &str, r: zbus::Result<T>) -> Option<T> {
    r.map_err(|e| eprintln!("taunus-net: {what}: {e}")).ok()
}

/// Like [`log`], but silent for errors that are a normal state: `expected` holds the last parts of
/// their D-Bus names.
pub(crate) fn log_unless<T>(what: &str, expected: &[&str], r: zbus::Result<T>) -> Option<T> {
    match r {
        Err(e) if is_one_of(&e, expected) => None,
        r => log(what, r),
    }
}

fn is_one_of(e: &zbus::Error, names: &[&str]) -> bool {
    use zbus::DBusError;
    let name = match e {
        zbus::Error::MethodError(name, ..) => name.to_string(),
        zbus::Error::FDO(e) => e.name().to_string(),
        _ => return false,
    };
    names.contains(&name.rsplit('.').next().unwrap_or(""))
}

/// The message of a D-Bus error, for the user.
pub(crate) fn err_text(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, msg, _) => msg.unwrap_or_else(|| name.to_string()),
        e => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method_error(name: &str) -> zbus::Error {
        let reply = zbus::message::Message::method_call("/", "M").unwrap().build(&()).unwrap();
        let name = zbus::names::OwnedErrorName::try_from(name).unwrap();
        zbus::Error::MethodError(name, None, reply)
    }

    #[test]
    fn only_expected_errors_stay_silent() {
        let busy = method_error("org.bluez.Error.InProgress");
        assert!(is_one_of(&busy, &["InProgress", "Busy"]));
        assert!(!is_one_of(&method_error("org.bluez.Error.NotReady"), &["InProgress", "Busy"]));
        let absent = zbus::fdo::Error::ServiceUnknown("gone".into());
        assert!(is_one_of(&zbus::Error::FDO(Box::new(absent)), &["ServiceUnknown"]));
        assert!(!is_one_of(&zbus::Error::InvalidReply, &["InProgress"]));
    }
}
