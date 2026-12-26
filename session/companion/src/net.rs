//! wifi.* and bt.*: libs/platform/net, the same as Settings uses, with agents of our own for what a
//! phone starts.
use crate::methods::{ok, params};
use crate::State;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use taunus_companion_ipc::Request;
use taunus_companion_proto::api::{
    BtAction, BtAsk, BtDevice, BtState, BtVerb, Join, Network, Switch, WifiState,
};
use taunus_companion_proto::Error;
use taunus_net as net;

/// A phone that changed the network over Wi-Fi has this long to come back (docs/COMPANION.md 2).
const ROLLBACK_AFTER: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Seen {
    wifi: Option<net::Wifi>,
    bt: Option<net::Bluetooth>,
    ask: Option<net::PairRequest>,
    /// of the network being joined, for iwd's question
    password: Option<(String, String)>,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
static NET: OnceLock<net::Net> = OnceLock::new();

fn seen<R>(f: impl FnOnce(&mut Seen) -> R) -> R {
    f(SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Seen::default))
}

fn event(e: net::Event) {
    match e {
        net::Event::Wifi(w) => seen(|s| s.wifi = Some(w)),
        net::Event::Bluetooth(b) => seen(|s| s.bt = Some(b)),
        net::Event::AskPair(a) => seen(|s| s.ask = a),
        net::Event::AskPassword(Some(name)) => {
            let password = seen(|s| s.password.take_if(|p| p.0 == name).map(|p| p.1));
            if let Some(n) = NET.get() {
                n.answer(password);
            }
        }
        _ => {}
    }
}

/// The worker, started with the first network request; waits for its first look.
fn handle() -> &'static net::Net {
    let n = NET.get_or_init(|| net::start_quiet(event));
    let started = Instant::now();
    while seen(|s| s.wifi.is_none() || s.bt.is_none()) && started.elapsed() < Duration::from_secs(3)
    {
        std::thread::sleep(Duration::from_millis(50));
    }
    n
}

fn wifi_of(w: &net::Wifi) -> WifiState {
    use net::Status;
    let error = w.networks.iter().find_map(|n| match n.status {
        Some(Status::WrongPassword) => Some("wrong password".to_string()),
        Some(Status::Failed) => Some("failed".to_string()),
        _ => None,
    });
    WifiState {
        available: w.available,
        powered: w.powered,
        scanning: w.scanning,
        connected: w.connected.clone(),
        networks: w
            .networks
            .iter()
            .map(|n| Network {
                ssid: n.name.clone(),
                security: n.kind.clone(),
                connected: n.connected,
                connecting: n.status == Some(Status::Connecting),
                known: n.known,
                dbm: n.dbm.round() as i32,
            })
            .collect(),
        error,
    }
}

fn bt_of(b: &net::Bluetooth, ask: Option<&net::PairRequest>) -> BtState {
    BtState {
        available: b.available,
        powered: b.powered,
        discovering: b.discovering,
        visible: b.visible,
        devices: b
            .devices
            .iter()
            .map(|d| BtDevice {
                id: d.path.clone(),
                name: d.name.clone(),
                paired: d.paired,
                connected: d.connected,
                icon: d.icon.clone(),
                busy: d.busy,
            })
            .collect(),
        ask: ask.map(|a| BtAsk { name: a.name.clone(), code: a.code.clone() }),
    }
}

pub fn wifi_state() -> WifiState {
    handle();
    seen(|s| s.wifi.as_ref().map(wifi_of)).unwrap_or_default()
}

pub fn bt_state() -> BtState {
    handle();
    seen(|s| s.bt.as_ref().map(|b| bt_of(b, s.ask.as_ref()))).unwrap_or_default()
}

fn path_of(ssid: &str) -> Option<String> {
    seen(|s| s.wifi.as_ref()?.networks.iter().find(|n| n.name == ssid).map(|n| n.path.clone()))
}

/// Whether the phone that asked is there again: over Bluetooth, or on a connection made after the
/// one it asked on.
pub fn came_back(peers: &[taunus_companion_ipc::Peer], id: &str, asked_on: u64) -> bool {
    peers.iter().any(|p| p.id == id && (p.bluetooth || p.conn > asked_on))
}

/// Run `undo` unless the phone shows up again.
fn roll_back(state: Arc<Mutex<State>>, r: &Request, undo: impl FnOnce() + Send + 'static) {
    let Some(id) = state.lock().unwrap().id_of(r.conn) else { return };
    let conn = r.conn;
    std::thread::spawn(move || {
        std::thread::sleep(ROLLBACK_AFTER);
        if came_back(&state.lock().unwrap().peers, &id, conn) {
            return;
        }
        eprintln!("taunus-companiond: the phone did not come back: undoing the network change");
        undo();
    });
}

fn rejoin(old: String) -> impl FnOnce() + Send + 'static {
    move || {
        // nothing changed after all (a wrong password, say, and iwd stayed)
        if wifi_state().connected.as_deref() == Some(old.as_str()) {
            return;
        }
        let n = handle();
        n.wifi_power(true);
        std::thread::sleep(Duration::from_secs(3));
        if let Some(path) = path_of(&old) {
            n.wifi_connect(&path);
        }
    }
}

/// A phone on Wi-Fi switched Wi-Fi off: back on, unless it comes back over Bluetooth.
pub fn guard_wifi_off(state: Arc<Mutex<State>>, r: &Request) {
    if !r.bluetooth {
        roll_back(state, r, || {
            if let Err(e) = net::radio::set_powered(net::radio::Radio::Wifi, true) {
                eprintln!("taunus-companiond: {e}");
            }
        });
    }
}

fn join(state: Arc<Mutex<State>>, r: &Request) -> Result<Value, Error> {
    let j: Join = params(r.p.clone())?;
    let n = handle();
    let old = seen(|s| s.wifi.as_ref().and_then(|w| w.connected.clone()));
    let path = path_of(&j.ssid).ok_or_else(|| Error::failed("that network is not in reach"))?;
    seen(|s| s.password = j.password.map(|p| (j.ssid.clone(), p)));
    n.wifi_connect(&path);
    if let Some(old) = old.filter(|o| *o != j.ssid && !r.bluetooth) {
        roll_back(state, r, rejoin(old));
    }
    Ok(json!({}))
}

fn scan() -> Result<Value, Error> {
    handle().wifi_scan();
    std::thread::sleep(Duration::from_millis(500));
    let started = Instant::now();
    while seen(|s| s.wifi.as_ref().is_some_and(|w| w.scanning))
        && started.elapsed() < Duration::from_secs(8)
    {
        std::thread::sleep(Duration::from_millis(200));
    }
    ok(wifi_state())
}

/// A phone's search for devices stops by itself: it may be gone.
fn discover(on: bool) {
    static LAST: AtomicU32 = AtomicU32::new(0);
    handle().bt_discover(on);
    let this = LAST.fetch_add(1, Ordering::SeqCst) + 1;
    if on {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(120));
            if LAST.load(Ordering::SeqCst) == this {
                handle().bt_discover(false);
            }
        });
    }
}

pub fn call(state: Arc<Mutex<State>>, r: &Request) -> Result<Value, Error> {
    let switch = || params::<Switch>(r.p.clone()).map(|s| s.on);
    match r.m.as_str() {
        "wifi.status" => ok(wifi_state()),
        "wifi.scan" => scan(),
        "wifi.join" => join(state, r),
        "wifi.disconnect" => {
            let old = wifi_state().connected;
            handle().wifi_disconnect();
            if let Some(old) = old.filter(|_| !r.bluetooth) {
                roll_back(state, r, rejoin(old));
            }
            Ok(json!({}))
        }
        "bt.status" => ok(bt_state()),
        "bt.discover" => {
            discover(switch()?);
            Ok(json!({}))
        }
        "bt.visible" => {
            let name = crate::look::info().name;
            handle().bt_visible(switch()?, &name);
            Ok(json!({}))
        }
        "bt.pair_answer" => {
            handle().answer_pair(switch()?);
            Ok(json!({}))
        }
        "bt.action" => {
            let a: BtAction = params(r.p.clone())?;
            if !bt_state().devices.iter().any(|d| d.id == a.id) {
                return Err(Error::invalid("no such device"));
            }
            let verb = match a.action {
                BtVerb::Connect => net::BtAction::Connect,
                BtVerb::Disconnect => net::BtAction::Disconnect,
                BtVerb::Pair => net::BtAction::Pair,
                BtVerb::Forget => net::BtAction::Forget,
            };
            handle().bt_action(&a.id, verb);
            Ok(json!({}))
        }
        _ => Err(Error::unsupported("unknown method")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taunus_companion_ipc::Peer;
    use taunus_companion_proto::Role;

    #[test]
    fn coming_back() {
        let peer = |conn, bluetooth| Peer {
            conn,
            id: "a".into(),
            name: String::new(),
            role: Role::Companion,
            bluetooth,
        };
        // the old connection lingering is not coming back
        assert!(!came_back(&[peer(5, false)], "a", 5));
        assert!(came_back(&[peer(7, false)], "a", 5));
        assert!(came_back(&[peer(3, true)], "a", 5));
        assert!(!came_back(&[peer(7, false)], "b", 5));
        assert!(!came_back(&[], "a", 5));
    }
}
