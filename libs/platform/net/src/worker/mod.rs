//! The worker thread: it owns the bus connection, registers the agents, reads both services after
//! their signals and runs the commands of the [`Net`] handle.
mod bluetooth;
mod commands;
mod listen;
mod refresh;

use crate::handle::{Cmd, PasswordSlot};
use crate::iwd_agent::IwdAgent;
use crate::{autopair, pairing, Attempts, Event, Net, Objects};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::blocking::Connection;

const AGENT_PATH: &str = "/org/taunus/agent";
const BT_AGENT_PATH: &str = "/org/taunus/btagent";
/// Signals arrive in bursts: read once they pause.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// Start the worker. `on_event` runs on worker threads. A failure to reach the system bus is
/// logged, and the handle then does nothing.
pub fn start(on_event: impl Fn(Event) + Send + Sync + 'static) -> Net {
    start_with(true, on_event)
}

/// `agents: false` = only watch and control, never answer passphrase/pairing requests (for tools
/// running next to the shell, which owns the agents).
pub fn start_with(agents: bool, on_event: impl Fn(Event) + Send + Sync + 'static) -> Net {
    spawn_worker(agents, agents, on_event)
}

/// Agents for what this process asks itself (a passphrase for its connect, pairing it started),
/// without taking over as the system's Bluetooth agent until it makes the device visible
/// (taunus-companiond).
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

struct Worker {
    conn: Connection,
    tx: mpsc::Sender<Cmd>,
    events: Arc<dyn Fn(Event) + Send + Sync>,
    pairing: pairing::Shared,
    /// answer passphrase and pairing questions
    agents: bool,
    default_agent: bool,
    iwd_objs: Arc<Mutex<Objects>>,
    bt_objs: Objects,
    attempts: Arc<Mutex<Attempts>>,
    /// agents registered with the current iwd / bluez instance
    iwd_registered: bool,
    bt_registered: bool,
    /// Bluetooth devices with a running action
    busy: Vec<String>,
    auto: autopair::Auto,
}

fn worker(
    rx: mpsc::Receiver<Cmd>,
    tx: mpsc::Sender<Cmd>,
    pending: PasswordSlot,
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
    listen::start(&conn, &tx);
    Worker {
        conn,
        tx,
        events,
        pairing,
        agents,
        default_agent,
        iwd_objs,
        bt_objs: Objects::new(),
        attempts,
        iwd_registered: !agents,
        bt_registered: !agents,
        busy: Vec::new(),
        auto: autopair::Auto::default(),
    }
    .run(rx);
    Ok(())
}

impl Worker {
    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        let mut want_refresh = true;
        loop {
            let cmd = if want_refresh {
                match rx.recv_timeout(DEBOUNCE) {
                    Ok(c) => Some(c),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(_) => return,
                }
            } else {
                match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => return,
                }
            };
            match cmd {
                Some(cmd) => want_refresh |= self.command(cmd),
                None => {
                    // debounce over: read both services
                    want_refresh = false;
                    self.refresh();
                }
            }
        }
    }
}
