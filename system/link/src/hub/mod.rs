//! Everything linkd decides: who is connected with which role, the code, pairing, and what goes
//! where. No I/O but the store and the channels to the connections, so all of it is tested without
//! a radio.
mod auth;
pub mod code;
mod conns;
mod local;
mod pairing;
mod phones;
mod requests;
mod setup;
#[cfg(test)]
mod tests;

use crate::store::Store;
use code::Codes;
pub use conns::clean_name;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;
use taunus_companion_ipc::{FromLink, Info};
use taunus_companion_proto::api::Phone;
use taunus_companion_proto::pake::Keys;
use taunus_companion_proto::{DeviceInfo, Fingerprint, Link, Role};
use tokio::sync::{mpsc, watch};

/// To a phone's connection.
#[derive(Debug, PartialEq)]
pub enum Out {
    Line(String),
    Close,
}

/// A client that does not keep up is dropped rather than piling up.
pub const QUEUE: usize = 256;

struct Conn {
    id: String,
    name: String,
    role: Role,
    link: Link,
    tx: mpsc::Sender<Out>,
    exporter: [u8; 32],
    /// the code exchange waiting for the phone's MAC, and which code it used
    pake: Option<(u64, Keys)>,
    /// a file transfer connection: no requests, closed with its phone
    transfer: bool,
    bucket: requests::Bucket,
}

struct Pairing {
    conn: u64,
    nonce: String,
    until: Instant,
}

/// A request to taunus-authd (its answer line). Replaced in tests.
pub type Authd = fn(&str) -> Result<String, String>;

pub struct Settings {
    pub authd_key: PathBuf,
    pub authd: Authd,
    pub build: String,
    /// used until companiond says otherwise
    pub info: Info,
}

/// Which listeners should run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wanted {
    pub bluetooth: bool,
    pub wifi: bool,
}

pub struct Hub {
    pub store: Store,
    conns: HashMap<u64, Conn>,
    next: u64,
    /// phones that typed the code since linkd started
    guests: HashMap<String, String>,
    /// the phone setting the device up
    setup: Option<(String, String)>,
    codes: Codes,
    /// connections waiting at the code card
    card: Vec<u64>,
    pairing: Option<Pairing>,
    shell: Option<mpsc::Sender<FromLink>>,
    companion: Option<mpsc::Sender<FromLink>>,
    passcode: bool,
    setup_done: bool,
    settings: Settings,
    info: Info,
    /// the last input.focus and input.pointer, for phones that come later
    input: HashMap<String, Value>,
    wanted: watch::Sender<Wanted>,
}

impl Hub {
    pub fn new(store: Store, settings: Settings) -> Hub {
        let info = settings.info.clone();
        let hub = Hub {
            store,
            conns: HashMap::new(),
            next: 0,
            guests: HashMap::new(),
            setup: None,
            codes: Codes::default(),
            card: Vec::new(),
            pairing: None,
            shell: None,
            companion: None,
            passcode: false,
            setup_done: false,
            settings,
            info,
            input: HashMap::new(),
            wanted: watch::channel(Wanted::default()).0,
        };
        hub.update_wanted();
        hub
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.store.identity.fingerprint()
    }

    pub fn wanted(&self) -> watch::Receiver<Wanted> {
        self.wanted.subscribe()
    }

    fn update_wanted(&self) {
        let on = self.store.access();
        let w = Wanted { bluetooth: on, wifi: on && !self.store.companions().is_empty() };
        self.wanted.send_if_modified(|old| std::mem::replace(old, w) != w);
    }

    pub fn device_info(&self) -> DeviceInfo {
        DeviceInfo {
            name: self.info.name.clone(),
            form: self.info.form.clone(),
            claimed: !self.setup_possible_ever(),
        }
    }

    /// Never claimed and Setup not finished: a code makes the setup phone.
    fn setup_possible_ever(&self) -> bool {
        !self.store.claimed() && !self.setup_done
    }

    fn to_shell(&self, m: FromLink) -> bool {
        self.shell.as_ref().is_some_and(|s| s.try_send(m).is_ok())
    }

    fn to_companion(&self, m: FromLink) -> bool {
        self.companion.as_ref().is_some_and(|s| s.try_send(m).is_ok())
    }

    fn to_session(&self, m: FromLink) {
        self.to_shell(m.clone());
        self.to_companion(m);
    }
}
