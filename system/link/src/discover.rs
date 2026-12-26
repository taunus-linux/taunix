//! Being found: the Bluetooth LE advertisement (BlueZ) and `_taunus._tcp` (avahi), both over the system bus. Each
//! runs while its guard lives, on a thread of its own, and retries (Bluetooth off, a daemon restarting).
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;
use taunus_companion_proto::{discovery, VERSION};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const ADVERT_PATH: &str = "/org/taunus/link/advertisement";
const RETRY: Duration = Duration::from_secs(10);

/// Dropping it stops the thread (which takes the advertisement back).
pub struct Guard(#[allow(dead_code)] mpsc::Sender<()>);

/// True when the guard is gone.
fn wait(stop: &mpsc::Receiver<()>, time: Duration) -> bool {
    !matches!(stop.recv_timeout(time), Err(mpsc::RecvTimeoutError::Timeout))
}

struct Advertisement {
    name: String,
    psm: u16,
}

#[zbus::interface(name = "org.bluez.LEAdvertisement1")]
impl Advertisement {
    fn release(&self) {}

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "peripheral".into()
    }

    #[zbus(property)]
    fn service_data(&self) -> HashMap<String, Value<'static>> {
        let data = discovery::advert(VERSION as u8, self.psm).to_vec();
        HashMap::from([(discovery::BLE_SERVICE_UUID.to_string(), Value::from(data))])
    }

    #[zbus(property)]
    fn local_name(&self) -> String {
        self.name.clone()
    }
}

/// The adapters that are powered and can advertise.
fn adapters(conn: &Connection) -> zbus::Result<Vec<OwnedObjectPath>> {
    let om = zbus::blocking::fdo::ObjectManagerProxy::builder(conn)
        .destination("org.bluez")?
        .path("/")?
        .build()?;
    Ok(om
        .get_managed_objects()?
        .into_iter()
        .filter(|(_, ifs)| ifs.contains_key("org.bluez.LEAdvertisingManager1"))
        .filter(|(_, ifs)| {
            ifs.iter().any(|(i, p)| {
                i.as_str() == "org.bluez.Adapter1"
                    && p.get("Powered")
                        .is_some_and(|v: &OwnedValue| matches!(&**v, Value::Bool(true)))
            })
        })
        .map(|(path, _)| path)
        .collect())
}

fn advertising(conn: &Connection, adapter: &OwnedObjectPath, method: &str) -> zbus::Result<()> {
    let path = ObjectPath::from_static_str_unchecked(ADVERT_PATH);
    let none: HashMap<&str, Value> = HashMap::new();
    let manager = "org.bluez.LEAdvertisingManager1";
    if method == "RegisterAdvertisement" {
        conn.call_method(Some("org.bluez"), adapter, Some(manager), method, &(path, none))?;
    } else {
        conn.call_method(Some("org.bluez"), adapter, Some(manager), method, &(path,))?;
    }
    Ok(())
}

pub fn advertise(name: String, psm: u16) -> Guard {
    let (tx, stop) = mpsc::channel();
    std::thread::spawn(move || loop {
        let run = || -> zbus::Result<()> {
            let conn = zbus::blocking::connection::Builder::system()?
                .serve_at(ADVERT_PATH, Advertisement { name: name.clone(), psm })?
                .build()?;
            let mut on: Vec<OwnedObjectPath> = Vec::new();
            loop {
                let now = adapters(&conn)?;
                // an adapter that was switched off lost its advertisement
                on.retain(|a| now.contains(a));
                for a in now {
                    if !on.contains(&a) {
                        match advertising(&conn, &a, "RegisterAdvertisement") {
                            Ok(()) => {
                                eprintln!(
                                    "taunus-linkd: advertising on {} (PSM {psm})",
                                    a.as_str()
                                );
                                on.push(a);
                            }
                            Err(e) => eprintln!("taunus-linkd: advertising: {e}"),
                        }
                    }
                }
                if wait(&stop, Duration::from_secs(5)) {
                    for a in &on {
                        let _ = advertising(&conn, a, "UnregisterAdvertisement");
                    }
                    return Ok(());
                }
            }
        };
        match run() {
            Ok(()) => return,
            Err(e) => eprintln!("taunus-linkd: Bluetooth: {e}"),
        }
        if wait(&stop, RETRY) {
            return;
        }
    });
    Guard(tx)
}

fn publish_once(conn: &Connection, name: &str) -> zbus::Result<()> {
    let server = "org.freedesktop.Avahi.Server";
    let group: OwnedObjectPath = conn
        .call_method(Some("org.freedesktop.Avahi"), "/", Some(server), "EntryGroupNew", &())?
        .body()
        .deserialize()?;
    let iface = "org.freedesktop.Avahi.EntryGroup";
    let txt: Vec<Vec<u8>> = vec![format!("v={VERSION}").into_bytes()];
    conn.call_method(
        Some("org.freedesktop.Avahi"),
        &group,
        Some(iface),
        "AddService",
        &(-1i32, -1i32, 0u32, name, discovery::MDNS_TYPE, "", "", discovery::TCP_PORT, txt),
    )?;
    conn.call_method(Some("org.freedesktop.Avahi"), &group, Some(iface), "Commit", &())?;
    Ok(())
}

pub fn publish(name: String) -> Guard {
    let (tx, stop) = mpsc::channel();
    std::thread::spawn(move || {
        // avahi drops what a connection published when it closes, and when avahi restarts: check who owns the name
        let mut published: Option<(Connection, String)> = None;
        loop {
            let r = (|| -> zbus::Result<()> {
                let conn = match &published {
                    Some((c, _)) => c.clone(),
                    None => Connection::system()?,
                };
                let owner = zbus::blocking::fdo::DBusProxy::new(&conn)?
                    .get_name_owner("org.freedesktop.Avahi".try_into()?)?
                    .to_string();
                if published.as_ref().is_none_or(|p| p.1 != owner) {
                    publish_once(&conn, &name)?;
                    published = Some((conn, owner));
                }
                Ok(())
            })();
            if let Err(e) = r {
                eprintln!("taunus-linkd: mDNS: {e}");
                published = None;
            }
            if wait(&stop, RETRY) {
                return;
            }
        }
    });
    Guard(tx)
}
