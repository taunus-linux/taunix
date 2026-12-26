//! What the session programs say (shell, companiond, Settings).
use super::Hub;
use serde_json::Value;
use std::time::Instant;
use taunus_companion_ipc::{AdminState, ClientKind, FromLink, ToLink};
use taunus_companion_proto::{Error, ToPhone};
use tokio::sync::mpsc;

impl Hub {
    /// A shell or companiond connected. False: one is there already (the first stays).
    pub fn attach(&mut self, kind: ClientKind, tx: mpsc::Sender<FromLink>) -> bool {
        let slot = match kind {
            ClientKind::Shell => &mut self.shell,
            ClientKind::Companion => &mut self.companion,
            ClientKind::Settings => return true,
        };
        if slot.as_ref().is_some_and(|s| !s.is_closed()) {
            return false;
        }
        *slot = Some(tx.clone());
        let _ = tx.try_send(FromLink::Phones(self.peers()));
        true
    }

    pub fn detach(&mut self, kind: ClientKind) {
        match kind {
            ClientKind::Shell => {
                self.shell = None;
                self.card.clear();
                self.pairing = None;
                self.input.clear();
            }
            ClientKind::Companion => self.companion = None,
            ClientKind::Settings => {}
        }
    }

    fn admin(&self) -> FromLink {
        FromLink::Admin(AdminState { access: self.store.access(), phones: self.phones(None) })
    }

    /// One message of an attached client; the return value is its answer (Settings).
    pub fn local(&mut self, kind: ClientKind, m: ToLink, now: Instant) -> Option<FromLink> {
        use ClientKind::{Companion, Settings, Shell};
        match (kind, m) {
            (Shell, ToLink::State { passcode, setup_done }) => {
                self.session_state(passcode, setup_done)
            }
            (Shell, ToLink::CodeDismissed) => self.code_dismissed(now),
            (Shell, ToLink::PairToken { conn, token }) => self.pair_token(conn, &token),
            (Shell, ToLink::PairTap { conn }) => self.pair_tap(conn),
            (Shell, ToLink::PairFailed { conn, reason }) => {
                if self.pairing.as_ref().is_some_and(|p| p.conn == conn) {
                    self.fail_pairing(&reason);
                }
            }
            (Shell | Companion, ToLink::Reply { conn, id, ok, err }) => {
                let result = match err {
                    Some(e) => Err(e),
                    None => ok.ok_or_else(|| Error::failed("no answer")),
                };
                self.reply(conn, Some(id), result);
            }
            (Shell | Companion, ToLink::Event { name, p, conn }) => self.event(&name, p, conn),
            (Companion, ToLink::Info(info)) => {
                if info != self.info {
                    self.info = info;
                    let all: Vec<u64> = self.peers().iter().map(|p| p.conn).collect();
                    for conn in all {
                        self.announce_role(conn);
                    }
                }
            }
            (Settings, ToLink::Admin) => return Some(self.admin()),
            (Settings, ToLink::RemovePhone(id)) => {
                self.remove(&id);
                return Some(self.admin());
            }
            (Settings, ToLink::PhoneAccess(on)) => {
                self.set_access(on);
                return Some(self.admin());
            }
            (k, m) => eprintln!("taunus-linkd: {k:?} may not say {m:?}"),
        }
        None
    }

    fn event(&mut self, name: &str, p: Value, only: Option<u64>) {
        if only.is_none() && (name == "input.focus" || name == "input.pointer") {
            self.input.insert(name.to_string(), p.clone());
        }
        let to: Vec<u64> = self
            .conns
            .iter()
            .filter(|(n, c)| only.is_none_or(|o| o == **n) && !c.transfer && c.role.receives(name))
            .map(|(n, _)| *n)
            .collect();
        for conn in to {
            self.send(conn, &ToPhone::Event { name: name.into(), params: p.clone() });
        }
    }

    /// A file transfer of connection `conn`: companiond is asked to take it. False: it cannot.
    pub fn transfer_wanted(
        &mut self,
        conn: u64,
        header: taunus_companion_proto::transfer::Header,
    ) -> bool {
        self.to_companion(FromLink::Transfer { conn, header })
    }

    /// The role of a transfer connection allows it (companions over Wi-Fi).
    pub fn may_transfer(&self, conn: u64) -> bool {
        use taunus_companion_proto::{Link, Role};
        self.conns.get(&conn).is_some_and(|c| c.role == Role::Companion && c.link == Link::Wifi)
    }
}

impl Hub {
    /// Nothing proven yet.
    pub fn unproven(&self, conn: u64) -> bool {
        self.conns.get(&conn).is_some_and(|c| c.role == taunus_companion_proto::Role::None)
    }
}
