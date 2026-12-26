//! Who may pair over Bluetooth: the device the user picked here, or, while this device is visible,
//! one the user confirms on screen. Everything else (a device in range pairing by itself, an
//! untrusted device's services) is refused. A code both sides can show is compared by the user,
//! also for a picked device. What was agreed to is trusted once paired, so BlueZ does not ask for
//! its services again.
use crate::dbus::{call, log};
use crate::objects::{flag, props, text, with_iface};
use crate::{Event, Objects, BLUEZ};
use std::sync::{Arc, Mutex};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, Value};

/// Seconds the device stays visible.
const VISIBLE_SECONDS: u32 = 180;
const ADAPTER: &str = "org.bluez.Adapter1";

/// A device asking to pair, for the user to confirm.
#[derive(Clone, Debug, PartialEq)]
pub struct PairRequest {
    pub name: String,
    /// the six digits both sides show; None when the other device shows none
    pub code: Option<String>,
}

#[derive(Default)]
pub(crate) struct State {
    /// others may ask to pair
    visible: bool,
    /// the device the user is pairing from here, while that runs
    pub outgoing: Option<String>,
    /// the open question
    waiting: Option<async_channel::Sender<bool>>,
    /// confirmed on screen, not yet trusted
    accepted: Vec<String>,
    /// the last read of BlueZ (names)
    pub objects: Objects,
}

impl State {
    fn picked(&self, dev: &str) -> bool {
        self.outgoing.as_deref() == Some(dev)
    }

    /// A picked device without a code to compare needs no question.
    fn agreed(&self, dev: &str, code: Option<u32>) -> bool {
        self.picked(dev) && code.is_none()
    }

    /// Open a question about `dev`: only while visible or for the picked one, one at a time.
    fn question(
        &mut self,
        dev: &str,
        code: Option<u32>,
    ) -> Option<(PairRequest, async_channel::Receiver<bool>)> {
        if !(self.visible || self.picked(dev)) || self.waiting.is_some() {
            return None;
        }
        let (tx, rx) = async_channel::bounded(1);
        self.waiting = Some(tx);
        let name = props(&self.objects, dev, "org.bluez.Device1")
            .and_then(|d| text(d, "Alias").or(text(d, "Name")))
            .map(String::from)
            // not read yet: the address is in the path (.../dev_AA_BB_...)
            .unwrap_or_else(|| dev.rsplit("dev_").next().unwrap_or(dev).replace('_', ":"));
        Some((PairRequest { name, code: code.map(|c| format!("{c:06}")) }, rx))
    }

    pub fn answer(&mut self, yes: bool) {
        if let Some(tx) = self.waiting.take() {
            let _ = tx.try_send(yes);
        }
    }

    /// Confirmed devices that are paired by now: to be trusted.
    fn newly_paired(&mut self) -> Vec<String> {
        let objects = &self.objects;
        let (done, left) = std::mem::take(&mut self.accepted).into_iter().partition(|d| {
            props(objects, d, "org.bluez.Device1").is_some_and(|p| flag(p, "Paired"))
        });
        self.accepted = left;
        done
    }
}

pub(crate) type Shared = Arc<Mutex<State>>;

fn set(conn: &Connection, path: &str, iface: &str, name: &str, v: Value<'_>) {
    log(name, call(conn, BLUEZ, path, "org.freedesktop.DBus.Properties", "Set", &(iface, name, v)));
}

/// Let others find this device (as `name`) and ask to pair, or stop that.
pub(crate) fn set_visible(
    conn: &Connection,
    shared: &Shared,
    objects: &Objects,
    on: bool,
    name: &str,
) {
    let Some((path, _)) = with_iface(objects, ADAPTER).into_iter().next() else { return };
    {
        let mut s = shared.lock().unwrap();
        s.visible = on;
        if !on {
            s.answer(false);
        }
    }
    if on {
        set(conn, path, ADAPTER, "Alias", name.into());
        set(conn, path, ADAPTER, "DiscoverableTimeout", VISIBLE_SECONDS.into());
        set(conn, path, ADAPTER, "PairableTimeout", VISIBLE_SECONDS.into());
    }
    set(conn, path, ADAPTER, "Pairable", on.into());
    set(conn, path, ADAPTER, "Discoverable", on.into());
}

/// After each read of BlueZ: trust what got paired, and notice that the visible time is over.
pub(crate) fn refreshed(conn: &Connection, shared: &Shared, objects: &Objects) {
    let trust = {
        let mut s = shared.lock().unwrap();
        s.objects = objects.clone();
        if s.visible && with_iface(objects, ADAPTER).iter().all(|(_, a)| !flag(a, "Discoverable")) {
            s.visible = false;
        }
        s.newly_paired()
    };
    for d in trust {
        set(conn, &d, "org.bluez.Device1", "Trusted", true.into());
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
pub(crate) enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
}

/// BlueZ's agent (DisplayYesNo).
pub(crate) struct Agent {
    pub state: Shared,
    pub events: Arc<dyn Fn(Event) + Send + Sync>,
}

fn refuse(dev: &OwnedObjectPath, what: &str) -> AgentError {
    eprintln!("taunus-net: bluetooth {what} from {} refused", dev.as_str());
    AgentError::Rejected("not agreed to".into())
}

impl Agent {
    fn only_picked(&self, dev: &OwnedObjectPath, what: &str) -> Result<(), AgentError> {
        if self.state.lock().unwrap().picked(dev.as_str()) {
            Ok(())
        } else {
            Err(refuse(dev, what))
        }
    }

    async fn confirm(&self, dev: &OwnedObjectPath, code: Option<u32>) -> Result<(), AgentError> {
        let asked = {
            let mut s = self.state.lock().unwrap();
            if s.agreed(dev.as_str(), code) {
                return Ok(());
            }
            s.question(dev.as_str(), code)
        };
        let Some((request, answer)) = asked else { return Err(refuse(dev, "pairing")) };
        (self.events)(Event::AskPair(Some(request)));
        let yes = matches!(answer.recv().await, Ok(true));
        (self.events)(Event::AskPair(None));
        if !yes {
            return Err(refuse(dev, "pairing"));
        }
        self.state.lock().unwrap().accepted.push(dev.to_string());
        Ok(())
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl Agent {
    fn release(&self) {}
    // PINs of old devices: only for one picked here
    fn request_pin_code(&self, dev: OwnedObjectPath) -> Result<String, AgentError> {
        self.only_picked(&dev, "PIN request").map(|()| "0000".into())
    }
    fn display_pin_code(&self, dev: OwnedObjectPath, _pin: String) -> Result<(), AgentError> {
        self.only_picked(&dev, "PIN display")
    }
    fn request_passkey(&self, dev: OwnedObjectPath) -> Result<u32, AgentError> {
        self.only_picked(&dev, "passkey request").map(|()| 0)
    }
    fn display_passkey(&self, _dev: OwnedObjectPath, _passkey: u32, _entered: u16) {}
    async fn request_confirmation(
        &self,
        dev: OwnedObjectPath,
        passkey: u32,
    ) -> Result<(), AgentError> {
        self.confirm(&dev, Some(passkey)).await
    }
    async fn request_authorization(&self, dev: OwnedObjectPath) -> Result<(), AgentError> {
        self.confirm(&dev, None).await
    }
    fn authorize_service(&self, dev: OwnedObjectPath, _uuid: String) -> Result<(), AgentError> {
        let s = self.state.lock().unwrap();
        if s.picked(dev.as_str()) || s.accepted.iter().any(|d| d == dev.as_str()) {
            Ok(())
        } else {
            Err(refuse(&dev, "service"))
        }
    }
    fn cancel(&self) {
        self.state.lock().unwrap().answer(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Prop;

    const DEV: &str = "/org/bluez/hci0/dev_AA_BB";

    #[test]
    fn asked_only_while_visible_and_one_at_a_time() {
        let mut s = State::default();
        assert!(s.question(DEV, Some(42)).is_none(), "not visible");
        s.visible = true;
        let (request, answer) = s.question(DEV, Some(42)).unwrap();
        assert_eq!(request, PairRequest { name: "AA:BB".into(), code: Some("000042".into()) });
        assert!(s.question(DEV, None).is_none(), "one question open");
        s.answer(true);
        assert_eq!(answer.try_recv(), Ok(true));
        assert!(s.question(DEV, None).is_some());
    }

    #[test]
    fn picked_here() {
        let mut s = State::default();
        assert!(!s.picked(DEV));
        s.outgoing = Some(DEV.into());
        assert!(s.picked(DEV));
        assert!(!s.picked("/org/bluez/hci0/dev_CC"));
    }

    #[test]
    fn a_code_is_compared_also_for_the_picked_device() {
        let mut s = State { outgoing: Some(DEV.into()), ..State::default() };
        assert!(s.agreed(DEV, None));
        assert!(!s.agreed(DEV, Some(42)));
        assert!(
            s.question("/org/bluez/hci0/dev_CC", Some(42)).is_none(),
            "not visible, not picked"
        );
        let (request, _answer) = s.question(DEV, Some(42)).unwrap();
        assert_eq!(request.code.as_deref(), Some("000042"));
    }

    #[test]
    fn trusted_only_once_paired() {
        let mut s = State { accepted: vec![DEV.into()], ..State::default() };
        assert!(s.newly_paired().is_empty());
        s.objects
            .entry(DEV.into())
            .or_default()
            .insert("org.bluez.Device1".into(), [("Paired".to_string(), Prop::Bool(true))].into());
        assert_eq!(s.newly_paired(), [DEV]);
        assert!(s.newly_paired().is_empty());
    }
}
