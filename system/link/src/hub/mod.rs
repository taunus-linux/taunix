//! Everything linkd decides: who is connected with which role, the code, pairing, and what goes where. No I/O but
//! the store and the channels to the connections, so all of it is tested without a radio.
mod auth;
pub mod code;
mod local;
mod phones;
mod requests;
mod setup;
#[cfg(test)]
mod tests;

use crate::store::{self, Store};
use code::Codes;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;
use taunus_companion_ipc::{FromLink, Info, Peer};
use taunus_companion_proto::api::Phone;
use taunus_companion_proto::pake::Keys;
use taunus_companion_proto::{
    discovery, DeviceInfo, Error, Fingerprint, Link, Role, ToPhone, MAX_LINE,
};
use tokio::sync::{mpsc, watch};

/// To a phone's connection.
#[derive(Debug, PartialEq)]
pub enum Out {
    Line(String),
    Close,
}

/// A client that does not keep up is dropped rather than piling up.
pub const QUEUE: usize = 256;
/// Connections at once, and how many of them may have proven nothing.
const MAX_CONNS: usize = 16;
const MAX_UNPROVEN: usize = 4;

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

/// A phone's name: one line, short.
pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
    let n = n.trim();
    if n.is_empty() {
        "Phone".into()
    } else {
        n.into()
    }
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

    fn role_of(&self, id: &str, link: Link) -> Role {
        if self.store.is_companion(id) {
            Role::Companion
        } else if link == Link::Wifi {
            Role::None
        } else if self.setup.as_ref().is_some_and(|s| s.0 == id) && self.setup_possible_ever() {
            Role::Setup
        } else if self.guests.contains_key(id) && self.guests_allowed() {
            Role::Guest
        } else {
            Role::None
        }
    }

    fn guests_allowed(&self) -> bool {
        self.passcode || taunus_core::DEBUG_BUILD
    }

    /// A phone finished TLS and said hello. None: no room (or access is off).
    pub fn connect(
        &mut self,
        fp: Fingerprint,
        name: &str,
        link: Link,
        exporter: [u8; 32],
        tx: mpsc::Sender<Out>,
        transfer: bool,
    ) -> Option<u64> {
        let (id, name) = (fp.hex(), clean_name(name));
        let role = self.role_of(&id, link);
        let unproven = self.conns.values().filter(|c| c.role == Role::None).count();
        if !self.store.access()
            || self.conns.len() >= MAX_CONNS
            || (role == Role::None && unproven >= MAX_UNPROVEN)
        {
            return None;
        }
        self.next += 1;
        let conn = self.next;
        if role == Role::Companion {
            self.store.seen(&id, if transfer { "" } else { &name }, store::now());
        }
        self.conns.insert(
            conn,
            Conn {
                id,
                name,
                role,
                link,
                tx,
                exporter,
                pake: None,
                transfer,
                bucket: Default::default(),
            },
        );
        if !transfer {
            self.send(
                conn,
                &ToPhone::Welcome {
                    version: taunus_companion_proto::VERSION,
                    role,
                    device: self.device_info(),
                },
            );
            if role != Role::None {
                self.announce_role(conn);
                self.peers_changed();
            }
        }
        Some(conn)
    }

    pub fn disconnect(&mut self, conn: u64) {
        let Some(c) = self.conns.remove(&conn) else { return };
        if c.transfer {
            return;
        }
        if self.pairing.as_ref().is_some_and(|p| p.conn == conn) {
            self.end_pairing();
        }
        self.leave_card(conn);
        self.to_session(FromLink::Gone(conn));
        if c.role != Role::None {
            self.peers_changed();
        }
    }

    fn send(&mut self, conn: u64, m: &ToPhone) {
        let Some(c) = self.conns.get(&conn) else { return };
        let mut line = m.to_line();
        if line.len() > MAX_LINE {
            line = match m {
                ToPhone::Reply { id, .. } => {
                    ToPhone::Reply { id: *id, result: Err(Error::failed("the answer is too long")) }
                        .to_line()
                }
                _ => return,
            };
        }
        if c.tx.try_send(Out::Line(line)).is_err() {
            self.close(conn);
        }
    }

    fn reply(&mut self, conn: u64, id: Option<u32>, result: Result<Value, Error>) {
        if let Some(id) = id {
            self.send(conn, &ToPhone::Reply { id, result });
        }
    }

    /// End a connection: what is queued still goes out, then it closes.
    fn close(&mut self, conn: u64) {
        let Some(c) = self.conns.get(&conn) else { return };
        // a full queue: dropping our sender ends the connection too
        let _ = c.tx.try_send(Out::Close);
        self.disconnect(conn);
    }

    /// Every connection of a phone.
    fn close_phone(&mut self, id: &str) {
        let all: Vec<u64> =
            self.conns.iter().filter(|(_, c)| c.id == id).map(|(n, _)| *n).collect();
        for conn in all {
            self.close(conn);
        }
    }

    fn announce_role(&mut self, conn: u64) {
        let Some(role) = self.conns.get(&conn).map(|c| c.role) else { return };
        let mut info =
            self.info.role_info(role, self.fingerprint().hex(), self.settings.build.clone());
        if role == Role::Companion {
            info.addresses = taunus_companion_ipc::addresses();
            info.port = Some(discovery::TCP_PORT);
        }
        self.send(conn, &ToPhone::event("role", info));
        if role != Role::None {
            for (name, p) in self.input.clone() {
                if role.receives(&name) {
                    self.send(conn, &ToPhone::Event { name, params: p });
                }
            }
        }
    }

    fn set_role(&mut self, conn: u64, role: Role) {
        let Some(c) = self.conns.get_mut(&conn) else { return };
        if c.role == role {
            return;
        }
        c.role = role;
        self.announce_role(conn);
        self.peers_changed();
    }

    pub fn peers(&self) -> Vec<Peer> {
        let mut v: Vec<Peer> = self
            .conns
            .iter()
            .filter(|(_, c)| c.role != Role::None && !c.transfer)
            .map(|(n, c)| Peer {
                conn: *n,
                id: c.id.clone(),
                name: c.name.clone(),
                role: c.role,
                bluetooth: c.link == Link::Bluetooth,
            })
            .collect();
        v.sort_by_key(|p| p.conn);
        v
    }

    fn peers_changed(&mut self) {
        let p = self.peers();
        self.to_session(FromLink::Phones(p));
    }

    fn to_shell(&mut self, m: FromLink) -> bool {
        self.shell.as_ref().is_some_and(|s| s.try_send(m).is_ok())
    }

    fn to_companion(&mut self, m: FromLink) -> bool {
        self.companion.as_ref().is_some_and(|s| s.try_send(m).is_ok())
    }

    fn to_session(&mut self, m: FromLink) {
        self.to_shell(m.clone());
        self.to_companion(m);
    }
}
