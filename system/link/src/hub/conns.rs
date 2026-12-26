//! The connections: which role each has, what is sent to it, and its end.
use super::{Conn, Hub, Out};
use crate::store;
use serde_json::Value;
use taunus_companion_ipc::{FromLink, Peer};
use taunus_companion_proto::{discovery, Error, Fingerprint, Link, Role, ToPhone, MAX_LINE};
use tokio::sync::mpsc;

/// Connections at once, and how many of them may have proven nothing.
const MAX_CONNS: usize = 16;
const MAX_UNPROVEN: usize = 4;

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

    pub(super) fn guests_allowed(&self) -> bool {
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

    pub(super) fn send(&mut self, conn: u64, m: &ToPhone) {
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

    pub(super) fn reply(&mut self, conn: u64, id: Option<u32>, result: Result<Value, Error>) {
        if let Some(id) = id {
            self.send(conn, &ToPhone::Reply { id, result });
        }
    }

    /// End a connection: what is queued still goes out, then it closes.
    pub(super) fn close(&mut self, conn: u64) {
        let Some(c) = self.conns.get(&conn) else { return };
        // a full queue: dropping our sender ends the connection too
        let _ = c.tx.try_send(Out::Close);
        self.disconnect(conn);
    }

    /// Every connection of a phone.
    pub(super) fn close_phone(&mut self, id: &str) {
        let all: Vec<u64> =
            self.conns.iter().filter(|(_, c)| c.id == id).map(|(n, _)| *n).collect();
        for conn in all {
            self.close(conn);
        }
    }

    pub(super) fn announce_role(&mut self, conn: u64) {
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

    pub(super) fn set_role(&mut self, conn: u64, role: Role) {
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

    pub(super) fn peers_changed(&mut self) {
        let p = self.peers();
        self.to_session(FromLink::Phones(p));
    }
}
