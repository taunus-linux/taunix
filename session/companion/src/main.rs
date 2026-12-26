//! taunus-companiond (session user, started with the session): answers what a phone asks through
//! taunus-linkd, which has already checked that the phone's role allows it. Input goes to the shell
//! instead.
mod files;
mod look;
mod methods;
mod net;
mod services;
mod setup;
mod system;
mod thumb;
mod topics;
mod transfer;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use taunus_companion_ipc::{ClientKind, FromLink, Info, Peer, Request, Sender, ToLink};
use taunus_companion_proto::api::Audio;
use taunus_companion_proto::{Error, Role};
use taunus_settings_api::audio;

/// Requests worked on at once (some wait for a service).
const MAX_BUSY: usize = 16;

#[derive(Default)]
pub struct State {
    pub peers: Vec<Peer>,
    audio: Option<Audio>,
    info: Option<Info>,
    pub subs: topics::Subscriptions,
}

impl State {
    /// The phone on this connection.
    pub fn id_of(&self, conn: u64) -> Option<String> {
        self.peers.iter().find(|p| p.conn == conn).map(|p| p.id.clone())
    }

    fn set_peers(&mut self, peers: Vec<Peer>) {
        let conns: Vec<u64> = peers.iter().map(|p| p.conn).collect();
        self.subs.keep(&conns);
        self.peers = peers;
    }
}

fn event(tx: &Sender, name: &str, p: impl serde::Serialize) {
    match serde_json::to_value(p) {
        Ok(p) => {
            // a closed socket ends the session loop, which says so
            let _ = tx.send(&ToLink::Event { name: name.into(), p, conn: None });
        }
        Err(e) => eprintln!("taunus-companiond: event {name}: {e}"),
    }
}

/// Tell linkd the look if it is not the one it was last told.
fn tell_look(tx: &Sender, state: &Mutex<State>) {
    let info = look::info();
    if state.lock().unwrap().info.as_ref() != Some(&info) {
        state.lock().unwrap().info = Some(info.clone());
        let _ = tx.send(&ToLink::Info(info));
    }
}

/// Tell the phones that may use the volume when it changed; it is only read while one is there.
fn tell_audio(tx: &Sender, state: &Mutex<State>) {
    let listening =
        state.lock().unwrap().peers.iter().any(|p| matches!(p.role, Role::Guest | Role::Companion));
    if !listening {
        state.lock().unwrap().audio = None;
        return;
    }
    let Ok(a) = audio::get() else { return };
    let before = state.lock().unwrap().audio.replace(a);
    if before.is_some_and(|b| b != a) {
        event(tx, "audio.changed", a);
    }
}

/// Once a second: tell linkd the look, and the phones what changed.
fn watch(tx: Sender, state: Arc<Mutex<State>>, alive: Arc<()>) {
    let mut n = 0u32;
    let mut known = serde_json::Map::new();
    while Arc::strong_count(&alive) > 1 {
        // the look is asked less often: a picture wallpaper is looked up on disk
        if n.is_multiple_of(3) {
            tell_look(&tx, &state);
        }
        tell_audio(&tx, &state);
        topics::tell(&tx, &state, n, &mut known);
        n = n.wrapping_add(1);
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn answer(tx: &Sender, r: &Request, result: Result<serde_json::Value, Error>) {
    let Some(id) = r.id else { return };
    let (ok, err) = match result {
        Ok(v) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    let _ = tx.send(&ToLink::Reply { conn: r.conn, id, ok, err });
}

fn session(tx: Sender, rx: impl Iterator<Item = FromLink>) {
    let state = Arc::new(Mutex::new(State::default()));
    let alive = Arc::new(());
    let (t, s, a) = (tx.clone(), state.clone(), alive.clone());
    std::thread::spawn(move || watch(t, s, a));
    let busy = Arc::new(AtomicUsize::new(0));
    for m in rx {
        match m {
            FromLink::Phones(p) => state.lock().unwrap().set_peers(p),
            FromLink::Request(r) => {
                if busy.fetch_add(1, Ordering::SeqCst) >= MAX_BUSY {
                    busy.fetch_sub(1, Ordering::SeqCst);
                    answer(&tx, &r, Err(Error::rate(1)));
                    continue;
                }
                let (tx, busy, state) = (tx.clone(), busy.clone(), state.clone());
                std::thread::spawn(move || {
                    let result = methods::call(&state, &r);
                    answer(&tx, &r, result);
                    busy.fetch_sub(1, Ordering::SeqCst);
                });
            }
            FromLink::Transfer { conn, header } => transfer::start(conn, header),
            _ => {}
        }
    }
}

/// taunus-linkd's socket; `--socket PATH` for runs on a PC.
fn socket() -> &'static Path {
    static AT: OnceLock<PathBuf> = OnceLock::new();
    AT.get_or_init(|| {
        let mut args = std::env::args_os().skip(1);
        match (args.next(), args.next()) {
            (Some(a), Some(path)) if a == "--socket" => path.into(),
            _ => taunus_companion_ipc::SOCKET.into(),
        }
    })
}

fn main() {
    loop {
        if let Ok((tx, rx)) = taunus_companion_ipc::connect_to(socket(), ClientKind::Companion) {
            eprintln!("taunus-companiond: connected");
            session(tx, rx);
            eprintln!("taunus-companiond: taunus-linkd closed the connection");
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}
