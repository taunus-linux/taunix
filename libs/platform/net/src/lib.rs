//! Wi-Fi (iwd) and Bluetooth (BlueZ) for Settings and the shell.
//!
//! `start(on_event)` runs a worker thread with its own system-bus connection. The UI sends
//! commands through the returned `Net` handle and gets `Event`s back on the worker thread (the
//! caller forwards them to its UI thread, e.g. with `slint::invoke_from_event_loop`).
//! Any signal from iwd/BlueZ triggers a refresh (150 ms debounce), like the Python version did.
taunus_i18n::load!();
use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

mod attempt;
pub mod autopair;
mod pairing;
pub mod radio;
pub use attempt::{Attempts, Status};
pub use pairing::PairRequest;

pub const IWD: &str = "net.connman.iwd";
pub const BLUEZ: &str = "org.bluez";
const AGENT_PATH: &str = "/org/taunus/agent";
const BT_AGENT_PATH: &str = "/org/taunus/btagent";

// ---------------------------------------------------------------- plain data (testable)

#[derive(Clone, Debug, PartialEq)]
pub enum Prop {
    Bool(bool),
    Str(String),
    Int(i64),
    Other,
}

/// path -> interface -> property -> value (ObjectManager.GetManagedObjects, simplified)
pub type Objects = HashMap<String, HashMap<String, HashMap<String, Prop>>>;

fn props<'a>(o: &'a Objects, path: &str, iface: &str) -> Option<&'a HashMap<String, Prop>> {
    o.get(path)?.get(iface)
}
fn pb(p: &HashMap<String, Prop>, k: &str) -> bool {
    matches!(p.get(k), Some(Prop::Bool(true)))
}
fn ps<'a>(p: &'a HashMap<String, Prop>, k: &str) -> Option<&'a str> {
    match p.get(k) {
        Some(Prop::Str(s)) if !s.is_empty() => Some(s),
        _ => None,
    }
}
fn pi(p: &HashMap<String, Prop>, k: &str) -> Option<i64> {
    match p.get(k) {
        Some(Prop::Int(i)) => Some(*i),
        _ => None,
    }
}
fn of<'a>(o: &'a Objects, iface: &str) -> Vec<(&'a String, &'a HashMap<String, Prop>)> {
    let mut v: Vec<_> = o.iter().filter_map(|(p, i)| Some((p, i.get(iface)?))).collect();
    v.sort_by(|a, b| a.0.cmp(b.0));
    v
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub path: String,
    pub name: String,
    /// "open", "psk", "8021x", ...
    pub kind: String,
    /// joined (not just being joined)
    pub connected: bool,
    pub known: bool,
    /// of a network being joined, joined, or that the user tried in vain
    pub status: Option<Status>,
    /// signal in dBm (iwd gives 100 * dBm)
    pub dbm: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wifi {
    pub available: bool,
    pub powered: bool,
    pub scanning: bool,
    /// a network is being joined
    pub connecting: bool,
    pub connected: Option<String>,
    /// strongest first (iwd's order)
    pub networks: Vec<Network>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
    /// BlueZ icon name ("audio-headset", ...), "bluetooth" if unknown
    pub icon: String,
    pub rssi: i64,
    /// a connect/pair/disconnect is running
    pub busy: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bluetooth {
    pub available: bool,
    pub powered: bool,
    pub discovering: bool,
    /// others can find this device and ask to pair
    pub visible: bool,
    pub devices: Vec<Device>,
}

impl Bluetooth {
    pub fn connected_name(&self) -> Option<&str> {
        self.devices.iter().find(|d| d.connected).map(|d| d.name.as_str())
    }
}

pub fn station(o: &Objects) -> Option<(&String, &HashMap<String, Prop>)> {
    of(o, "net.connman.iwd.Station").into_iter().next()
}

pub fn wifi_state(o: &Objects, ordered: &[(String, i16)]) -> Wifi {
    let devs = of(o, "net.connman.iwd.Device");
    let st = station(o);
    // ConnectedNetwork (and the network's Connected) are set as soon as joining starts: the state tells which
    let state = st.and_then(|(_, s)| ps(s, "State")).unwrap_or("");
    let current = st.and_then(|(_, s)| ps(s, "ConnectedNetwork"));
    let joined = current.filter(|_| matches!(state, "connected" | "roaming"));
    let joining = current.filter(|_| state == "connecting");
    let connected = joined
        .and_then(|n| props(o, n, "net.connman.iwd.Network"))
        .and_then(|n| ps(n, "Name"))
        .map(String::from);
    let networks = ordered
        .iter()
        .map(|(path, strength)| {
            let n = props(o, path, "net.connman.iwd.Network");
            let get = |k| n.and_then(|n| ps(n, k)).unwrap_or("");
            Network {
                path: path.clone(),
                name: n.and_then(|n| ps(n, "Name")).unwrap_or("?").to_string(),
                kind: get("Type").to_string(),
                connected: joined == Some(path.as_str()),
                status: if joined == Some(path.as_str()) {
                    Some(Status::Connected)
                } else {
                    (joining == Some(path.as_str())).then_some(Status::Connecting)
                },
                known: n.is_some_and(|n| n.contains_key("KnownNetwork")),
                dbm: *strength as f32 / 100.0,
            }
        })
        .collect();
    Wifi {
        available: !devs.is_empty(),
        powered: devs.first().is_some_and(|d| pb(d.1, "Powered")),
        scanning: st.is_some_and(|s| pb(s.1, "Scanning")),
        connecting: state == "connecting",
        connected,
        networks,
    }
}

pub fn bt_state(o: &Objects, busy: &[String]) -> Bluetooth {
    let ad = of(o, "org.bluez.Adapter1").into_iter().next();
    let mut devices: Vec<Device> = of(o, "org.bluez.Device1")
        .into_iter()
        .filter(|(_, d)| ps(d, "Name").is_some() || pb(d, "Paired"))
        .map(|(p, d)| Device {
            path: p.clone(),
            name: ps(d, "Alias").or(ps(d, "Name")).or(ps(d, "Address")).unwrap_or("?").to_string(),
            paired: pb(d, "Paired"),
            connected: pb(d, "Connected"),
            icon: ps(d, "Icon").unwrap_or("bluetooth").to_string(),
            rssi: pi(d, "RSSI").unwrap_or(-200),
            busy: busy.contains(p),
        })
        .collect();
    devices.sort_by(|a, b| {
        (!a.connected, !a.paired, -a.rssi, a.name.to_lowercase()).cmp(&(
            !b.connected,
            !b.paired,
            -b.rssi,
            b.name.to_lowercase(),
        ))
    });
    Bluetooth {
        available: ad.is_some(),
        powered: ad.is_some_and(|a| pb(a.1, "Powered")),
        discovering: ad.is_some_and(|a| pb(a.1, "Discovering")),
        visible: ad.is_some_and(|a| pb(a.1, "Discoverable")),
        devices,
    }
}

fn prop(v: &OwnedValue) -> Prop {
    use zbus::zvariant::Value;
    match &**v {
        Value::Bool(b) => Prop::Bool(*b),
        Value::Str(s) => Prop::Str(s.to_string()),
        Value::ObjectPath(p) => Prop::Str(p.to_string()),
        Value::I16(i) => Prop::Int(*i as i64),
        Value::U16(i) => Prop::Int(*i as i64),
        Value::I32(i) => Prop::Int(*i as i64),
        Value::U32(i) => Prop::Int(*i as i64),
        Value::U8(i) => Prop::Int(*i as i64),
        Value::I64(i) => Prop::Int(*i),
        _ => Prop::Other,
    }
}

// ---------------------------------------------------------------- events / commands

#[derive(Clone, Debug)]
pub enum Event {
    Wifi(Wifi),
    Bluetooth(Bluetooth),
    /// iwd needs a passphrase for this network (answer with `Net::answer`); None = request withdrawn
    AskPassword(Option<String>),
    /// a Wi-Fi connect finished: None = ok, Some(error message)
    WifiConnected(Option<String>),
    /// a Bluetooth connect/pair/disconnect finished
    BluetoothDone(Option<String>),
    /// a device asks to pair (answer with `Net::answer_pair`); None = the question is over
    AskPair(Option<PairRequest>),
}

enum Cmd {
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
    fn toggle(paired: bool, connected: bool) -> BtAction {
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
    tx: mpsc::Sender<Cmd>,
    pending: Arc<Mutex<Option<async_channel::Sender<Option<String>>>>>,
    pairing: pairing::Shared,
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
    /// Pair a remote or keyboard held in pairing mode by itself, for as long as this is on ([`autopair`]).
    pub fn bt_auto_input(&self, on: bool) {
        let _ = self.tx.send(Cmd::BtAutoInput(on));
    }
    pub fn answer_pair(&self, yes: bool) {
        self.pairing.lock().unwrap().answer(yes);
    }
}

// ---------------------------------------------------------------- agents

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "net.connman.iwd.Agent.Error")]
enum IwdAgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Canceled(String),
}

struct IwdAgent {
    pending: Arc<Mutex<Option<async_channel::Sender<Option<String>>>>>,
    names: Arc<Mutex<Objects>>,
    attempts: Arc<Mutex<Attempts>>,
    events: Arc<dyn Fn(Event) + Send + Sync>,
}

#[zbus::interface(name = "net.connman.iwd.Agent")]
impl IwdAgent {
    fn release(&self) {}

    async fn request_passphrase(&self, network: OwnedObjectPath) -> Result<String, IwdAgentError> {
        let name = props(&self.names.lock().unwrap(), network.as_str(), "net.connman.iwd.Network")
            .and_then(|n| ps(n, "Name"))
            .unwrap_or("network")
            .to_string();
        let (tx, rx) = async_channel::bounded(1);
        *self.pending.lock().unwrap() = Some(tx);
        self.attempts.lock().unwrap().asked(network.as_str());
        (self.events)(Event::AskPassword(Some(name)));
        match rx.recv().await {
            Ok(Some(pw)) => Ok(pw),
            _ => Err(IwdAgentError::Canceled("canceled".into())),
        }
    }

    fn request_private_key_passphrase(
        &self,
        _network: OwnedObjectPath,
    ) -> Result<String, IwdAgentError> {
        Err(IwdAgentError::Canceled("not supported".into()))
    }
    fn request_user_name_and_password(
        &self,
        _network: OwnedObjectPath,
    ) -> Result<(String, String), IwdAgentError> {
        Err(IwdAgentError::Canceled("not supported".into()))
    }
    fn request_user_password(
        &self,
        _network: OwnedObjectPath,
        _user: String,
    ) -> Result<String, IwdAgentError> {
        Err(IwdAgentError::Canceled("not supported".into()))
    }

    fn cancel(&self, _reason: String) {
        if let Some(tx) = self.pending.lock().unwrap().take() {
            let _ = tx.try_send(None);
        }
        (self.events)(Event::AskPassword(None));
    }
}

// ---------------------------------------------------------------- worker

fn managed(conn: &Connection, service: &str) -> zbus::Result<Objects> {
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
                    (i.to_string(), ps.iter().map(|(k, v)| (k.clone(), prop(v))).collect())
                })
                .collect();
            (p.to_string(), ifs)
        })
        .collect())
}

fn call(
    conn: &Connection,
    service: &str,
    path: &str,
    iface: &str,
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> zbus::Result<zbus::Message> {
    conn.call_method(Some(service), path, Some(iface), method, body)
}

fn set_bool(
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

fn log<T>(what: &str, r: zbus::Result<T>) -> Option<T> {
    r.map_err(|e| eprintln!("taunus-net: {what}: {e}")).ok()
}

fn err_text(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, msg, _) => msg.unwrap_or_else(|| name.to_string()),
        e => e.to_string(),
    }
}

/// Start the worker. `on_event` runs on worker threads.
pub fn start(on_event: impl Fn(Event) + Send + Sync + 'static) -> Net {
    start_with(true, on_event)
}

/// `agents: false` = only watch and control, never answer passphrase/pairing requests (for tools
/// running next to the shell, which owns the agents).
pub fn start_with(agents: bool, on_event: impl Fn(Event) + Send + Sync + 'static) -> Net {
    spawn_worker(agents, agents, on_event)
}

/// Agents for what this process asks itself (a passphrase for its connect, pairing it started), without taking
/// over as the system's Bluetooth agent until it makes the device visible (taunus-companiond).
pub fn start_quiet(on_event: impl Fn(Event) + Send + Sync + 'static) -> Net {
    spawn_worker(true, false, on_event)
}

fn spawn_worker(
    agents: bool,
    default_agent: bool,
    on_event: impl Fn(Event) + Send + Sync + 'static,
) -> Net {
    let (tx, rx) = mpsc::channel();
    let pending = Arc::new(Mutex::new(None));
    let pairing = pairing::Shared::default();
    let net = Net { tx: tx.clone(), pending: pending.clone(), pairing: pairing.clone() };
    let events: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(on_event);
    std::thread::Builder::new()
        .name("taunus-net".into())
        .spawn(move || {
            if let Err(e) = worker(rx, tx, pending, pairing, events, (agents, default_agent)) {
                eprintln!("taunus-net: {e}");
            }
        })
        .expect("spawn net worker");
    net
}

fn worker(
    rx: mpsc::Receiver<Cmd>,
    tx: mpsc::Sender<Cmd>,
    pending: Arc<Mutex<Option<async_channel::Sender<Option<String>>>>>,
    pairing: pairing::Shared,
    events: Arc<dyn Fn(Event) + Send + Sync>,
    (agents, default_agent): (bool, bool),
) -> zbus::Result<()> {
    let conn = Connection::system()?;
    let iwd_objs: Arc<Mutex<Objects>> = Arc::default();
    let attempts: Arc<Mutex<Attempts>> = Arc::default();
    if agents {
        let agent = IwdAgent {
            pending,
            names: iwd_objs.clone(),
            attempts: attempts.clone(),
            events: events.clone(),
        };
        conn.object_server().at(AGENT_PATH, agent)?;
        conn.object_server()
            .at(BT_AGENT_PATH, pairing::Agent { state: pairing.clone(), events: events.clone() })?;
    }

    // signals from either service (and their (re)appearance) -> refresh
    for svc in [IWD, BLUEZ] {
        let (c, t) = (conn.clone(), tx.clone());
        std::thread::spawn(move || -> zbus::Result<()> {
            let rule = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .sender(svc)?
                .build();
            for _ in zbus::blocking::MessageIterator::for_match_rule(rule, &c, Some(64))? {
                if t.send(Cmd::Refresh).is_err() {
                    break;
                }
            }
            Ok(())
        });
    }
    let (c, t) = (conn.clone(), tx.clone());
    std::thread::spawn(move || -> zbus::Result<()> {
        let dbus = zbus::blocking::fdo::DBusProxy::new(&c)?;
        for sig in dbus.receive_name_owner_changed()? {
            let Ok(a) = sig.args() else { continue };
            if a.name.as_str() == IWD || a.name.as_str() == BLUEZ {
                let _ = t.send(Cmd::Refresh);
            }
        }
        Ok(())
    });

    let mut registered = (!agents, !agents); // agents registered with the current iwd / bluez instance
    let mut busy: Vec<String> = Vec::new();
    let mut bt_objs = Objects::new();
    let mut auto = autopair::Auto::default();
    let mut want_refresh = true;
    loop {
        let cmd = if want_refresh {
            match rx.recv_timeout(Duration::from_millis(150)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(_) => return Ok(()),
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return Ok(()),
            }
        };
        let Some(cmd) = cmd else {
            // debounce over: read both services
            want_refresh = false;
            let iwd = managed(&conn, IWD).ok();
            if iwd.is_some() && !registered.0 {
                registered.0 = log(
                    "iwd agent",
                    call(
                        &conn,
                        IWD,
                        "/net/connman/iwd",
                        "net.connman.iwd.AgentManager",
                        "RegisterAgent",
                        &zbus::zvariant::ObjectPath::from_static_str_unchecked(AGENT_PATH),
                    ),
                )
                .is_some();
            }
            registered.0 &= iwd.is_some() || !agents;
            let iwd = iwd.unwrap_or_default();
            let ordered: Vec<(String, i16)> = station(&iwd)
                .and_then(|(p, _)| {
                    let m =
                        call(&conn, IWD, p, "net.connman.iwd.Station", "GetOrderedNetworks", &())
                            .ok()?;
                    let v: Vec<(OwnedObjectPath, i16)> = m.body().deserialize().ok()?;
                    Some(v.into_iter().map(|(p, s)| (p.to_string(), s)).collect())
                })
                .unwrap_or_default();
            let mut wifi = wifi_state(&iwd, &ordered);
            attempts.lock().unwrap().apply(&mut wifi);
            events(Event::Wifi(wifi));
            *iwd_objs.lock().unwrap() = iwd;

            let bt = managed(&conn, BLUEZ).ok();
            if bt.is_some() && !registered.1 {
                let p = zbus::zvariant::ObjectPath::from_static_str_unchecked(BT_AGENT_PATH);
                registered.1 = log(
                    "bt agent",
                    call(
                        &conn,
                        BLUEZ,
                        "/org/bluez",
                        "org.bluez.AgentManager1",
                        "RegisterAgent",
                        &(&p, "DisplayYesNo"),
                    ),
                )
                .is_some();
                if registered.1 && default_agent {
                    log(
                        "bt default agent",
                        call(
                            &conn,
                            BLUEZ,
                            "/org/bluez",
                            "org.bluez.AgentManager1",
                            "RequestDefaultAgent",
                            &p,
                        ),
                    );
                }
            }
            registered.1 &= bt.is_some() || !agents;
            bt_objs = bt.unwrap_or_default();
            if agents {
                pairing::refreshed(&conn, &pairing, &bt_objs);
            }
            if let Some(dev) = auto.step(&conn, &bt_objs, !busy.is_empty()) {
                let _ = tx.send(Cmd::BtToggle(dev));
            }
            events(Event::Bluetooth(bt_state(&bt_objs, &busy)));
            continue;
        };
        let iwd = iwd_objs.lock().unwrap().clone();
        let adapter = of(&bt_objs, "org.bluez.Adapter1")
            .into_iter()
            .next()
            .map(|(p, a)| (p.clone(), a.clone()));
        match cmd {
            Cmd::Refresh => {}
            Cmd::WifiPower(on) => {
                for (p, _) in of(&iwd, "net.connman.iwd.Device") {
                    log(
                        "wifi power",
                        set_bool(&conn, IWD, p, "net.connman.iwd.Device", "Powered", on),
                    );
                }
            }
            Cmd::WifiScan => {
                if let Some((p, _)) = station(&iwd) {
                    let _ = call(&conn, IWD, p, "net.connman.iwd.Station", "Scan", &());
                    // "busy" while one runs: fine
                }
            }
            Cmd::WifiDisconnect => {
                if let Some((p, _)) = station(&iwd) {
                    log(
                        "wifi disconnect",
                        call(&conn, IWD, p, "net.connman.iwd.Station", "Disconnect", &()),
                    );
                }
            }
            Cmd::WifiConnect(path) => {
                // runs while the agent may ask for a passphrase: never on this thread
                let (c, ev, t, tried) =
                    (conn.clone(), events.clone(), tx.clone(), attempts.clone());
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
            Cmd::BtPower(on) => {
                if let Some((p, _)) = &adapter {
                    log("bt power", set_bool(&conn, BLUEZ, p, "org.bluez.Adapter1", "Powered", on));
                }
            }
            Cmd::BtDiscover(on) => {
                if let Some((p, a)) = &adapter {
                    if pb(a, "Powered") && pb(a, "Discovering") != on {
                        let _ = call(
                            &conn,
                            BLUEZ,
                            p,
                            "org.bluez.Adapter1",
                            if on { "StartDiscovery" } else { "StopDiscovery" },
                            &(),
                        );
                    }
                }
            }
            Cmd::BtToggle(path) => {
                let Some(d) = props(&bt_objs, &path, "org.bluez.Device1") else { continue };
                let _ = tx.send(Cmd::BtAction(
                    path,
                    BtAction::toggle(pb(d, "Paired"), pb(d, "Connected")),
                ));
            }
            Cmd::BtAction(path, action) => {
                if props(&bt_objs, &path, "org.bluez.Device1").is_none() {
                    continue;
                }
                let Some(adapter_path) = adapter.as_ref().map(|(p, _)| p.clone()) else { continue };
                if busy.contains(&path) {
                    continue;
                }
                busy.push(path.clone());
                events(Event::Bluetooth(bt_state(&bt_objs, &busy)));
                let (c, ev, t, pairing) =
                    (conn.clone(), events.clone(), tx.clone(), pairing.clone());
                std::thread::spawn(move || {
                    let dev =
                        |m: &str| call(&c, BLUEZ, &path, "org.bluez.Device1", m, &()).map(|_| ());
                    let r = match action {
                        BtAction::Disconnect => dev("Disconnect"),
                        BtAction::Connect => dev("Connect"),
                        BtAction::Pair => {
                            // the agent says yes to this device only while this runs
                            pairing.lock().unwrap().outgoing = Some(path.clone());
                            let r = dev("Pair");
                            pairing.lock().unwrap().outgoing = None;
                            r.and_then(|_| {
                                log(
                                    "bt trust",
                                    set_bool(
                                        &c,
                                        BLUEZ,
                                        &path,
                                        "org.bluez.Device1",
                                        "Trusted",
                                        true,
                                    ),
                                );
                                dev("Connect")
                            })
                        }
                        BtAction::Forget => zbus::zvariant::ObjectPath::try_from(path.as_str())
                            .map_err(zbus::Error::from)
                            .and_then(|p| {
                                call(
                                    &c,
                                    BLUEZ,
                                    &adapter_path,
                                    "org.bluez.Adapter1",
                                    "RemoveDevice",
                                    &(p,),
                                )
                                .map(|_| ())
                            }),
                    };
                    ev(Event::BluetoothDone(r.err().map(err_text)));
                    let _ = t.send(Cmd::BtDone(path));
                });
            }
            Cmd::BtDone(path) => busy.retain(|p| *p != path),
            Cmd::BtAutoInput(on) => auto.on = on,
            Cmd::BtVisible(on, name) => {
                if agents {
                    // who made the device visible answers who then asks to pair
                    if on {
                        let p =
                            zbus::zvariant::ObjectPath::from_static_str_unchecked(BT_AGENT_PATH);
                        log(
                            "bt default agent",
                            call(
                                &conn,
                                BLUEZ,
                                "/org/bluez",
                                "org.bluez.AgentManager1",
                                "RequestDefaultAgent",
                                &p,
                            ),
                        );
                    }
                    pairing::set_visible(&conn, &pairing, &bt_objs, on, &name);
                }
            }
        }
        want_refresh = true;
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

    fn obj(entries: &[(&str, &str, &[(&str, Prop)])]) -> Objects {
        let mut o = Objects::new();
        for (path, iface, ps) in entries {
            o.entry(path.to_string()).or_default().insert(
                iface.to_string(),
                ps.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            );
        }
        o
    }

    #[test]
    fn wifi() {
        let s = |v: &str| Prop::Str(v.into());
        let o = obj(&[
            ("/net/connman/iwd/0/4", "net.connman.iwd.Device", &[("Powered", Prop::Bool(true))]),
            (
                "/net/connman/iwd/0/4",
                "net.connman.iwd.Station",
                &[
                    ("State", s("connected")),
                    ("ConnectedNetwork", s("/n/home")),
                    ("Scanning", Prop::Bool(false)),
                ],
            ),
            (
                "/n/home",
                "net.connman.iwd.Network",
                &[
                    ("Name", s("Home")),
                    ("Type", s("psk")),
                    ("Connected", Prop::Bool(true)),
                    ("KnownNetwork", s("/k/1")),
                ],
            ),
            ("/n/cafe", "net.connman.iwd.Network", &[("Name", s("Cafe")), ("Type", s("open"))]),
        ]);
        let w = wifi_state(
            &o,
            &[("/n/home".into(), -4500), ("/n/cafe".into(), -7800), ("/n/gone".into(), -9000)],
        );
        assert!(w.available && w.powered && !w.scanning);
        assert_eq!(w.connected.as_deref(), Some("Home"));
        assert_eq!(w.networks.len(), 3);
        assert_eq!(
            (w.networks[0].known, w.networks[0].connected, w.networks[0].dbm),
            (true, true, -45.0)
        );
        assert_eq!(
            (w.networks[1].name.as_str(), w.networks[1].kind.as_str(), w.networks[1].known),
            ("Cafe", "open", false)
        );
        assert_eq!(w.networks[2].name, "?");
        assert_eq!((w.networks[0].status, w.networks[1].status), (Some(Status::Connected), None));
        assert_eq!(wifi_state(&Objects::new(), &[]), Wifi::default());
        // while joining, iwd already calls the network connected: it is not
        let mut o = o;
        o.get_mut("/net/connman/iwd/0/4")
            .unwrap()
            .get_mut("net.connman.iwd.Station")
            .unwrap()
            .insert("State".into(), s("connecting"));
        let w = wifi_state(&o, &[("/n/home".into(), -4500)]);
        assert!(w.connecting && w.connected.is_none() && !w.networks[0].connected);
        assert_eq!(w.networks[0].status, Some(Status::Connecting));
    }

    #[test]
    fn bluetooth() {
        let s = |v: &str| Prop::Str(v.into());
        let o = obj(&[
            (
                "/org/bluez/hci0",
                "org.bluez.Adapter1",
                &[("Powered", Prop::Bool(true)), ("Discovering", Prop::Bool(true))],
            ),
            (
                "/org/bluez/hci0/a",
                "org.bluez.Device1",
                &[("Name", s("Zed")), ("RSSI", Prop::Int(-40))],
            ),
            (
                "/org/bluez/hci0/b",
                "org.bluez.Device1",
                &[("Name", s("Alpha")), ("RSSI", Prop::Int(-70))],
            ),
            (
                "/org/bluez/hci0/c",
                "org.bluez.Device1",
                &[
                    ("Alias", s("Headset")),
                    ("Name", s("WH-1000")),
                    ("Paired", Prop::Bool(true)),
                    ("Icon", s("audio-headset")),
                ],
            ),
            (
                "/org/bluez/hci0/d",
                "org.bluez.Device1",
                &[
                    ("Address", s("AA:BB")),
                    ("Paired", Prop::Bool(true)),
                    ("Connected", Prop::Bool(true)),
                ],
            ),
            ("/org/bluez/hci0/e", "org.bluez.Device1", &[("Address", s("CC:DD"))]), // nameless, unpaired: hidden
        ]);
        let b = bt_state(&o, &["/org/bluez/hci0/a".to_string()]);
        assert!(b.available && b.powered && b.discovering);
        let names: Vec<_> = b.devices.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["AA:BB", "Headset", "Zed", "Alpha"]);
        assert_eq!(b.connected_name(), Some("AA:BB"));
        assert_eq!(b.devices[1].icon, "audio-headset");
        assert_eq!(b.devices[3].icon, "bluetooth");
        assert!(b.devices[2].busy && !b.devices[3].busy);
    }
}
