//! The code (guest or setup), and what Setup finishing or the passcode going changes.
use super::Hub;
use crate::store;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::time::Instant;
use taunus_companion_ipc::{CodeCard, FromLink};
use taunus_companion_proto::api::{Confirm, PakeMsg};
use taunus_companion_proto::error::reason;
use taunus_companion_proto::pake::{Pake, Side};
use taunus_companion_proto::uri::CodeUri;
use taunus_companion_proto::{Code, Error, Role};

fn parse<T: serde::de::DeserializeOwned>(p: Value) -> Result<T, Error> {
    serde_json::from_value(p).map_err(|e| Error::invalid(e.to_string()))
}

fn expired() -> Error {
    Error::new(Code::Forbidden, "that code is no longer valid").because(reason::CODE_EXPIRED)
}

impl Hub {
    pub(super) fn code_start(&mut self, conn: u64, now: Instant) -> Result<Value, Error> {
        if self.shell.is_none() {
            return Err(Error::failed("the device is not ready yet"));
        }
        if !self.setup_possible_ever() && !self.guests_allowed() {
            return Err(Error::new(Code::Forbidden, "set a passcode on the device first")
                .because(reason::NO_PASSCODE));
        }
        let (code, left) = self.codes.start(now).map_err(Error::rate)?;
        if !self.card.contains(&conn) {
            self.card.push(conn);
        }
        let seconds = left.as_secs() as u32;
        let uri = CodeUri { code: code.clone(), device: self.fingerprint() }.to_uri();
        self.to_shell(FromLink::Code(Some(CodeCard { code, uri, seconds })));
        Ok(json!({"expires": seconds}))
    }

    pub(super) fn code_pake(&mut self, conn: u64, p: Value, now: Instant) -> Result<Value, Error> {
        let theirs: PakeMsg = parse(p)?;
        let theirs = B64.decode(theirs.msg).map_err(|_| Error::invalid("not base64"))?;
        let generation = self.codes.generation();
        let (code, _) = self.codes.live(now).ok_or_else(expired)?;
        let (pake, mine) = Pake::start(Side::Device, code);
        let c = self.conns.get_mut(&conn).ok_or_else(Error::busy)?;
        let keys = pake
            .finish(&theirs, &c.exporter)
            .ok_or_else(|| Error::invalid("not a code message"))?;
        c.pake = Some((generation, keys));
        Ok(json!(PakeMsg { msg: B64.encode(mine) }))
    }

    /// Ok: the device's MAC; the caller sends it and then calls [`Hub::proven`].
    pub(super) fn code_confirm(
        &mut self,
        conn: u64,
        p: Value,
        now: Instant,
    ) -> Result<Value, Error> {
        let theirs: Confirm = parse(p)?;
        let theirs = B64.decode(theirs.mac).map_err(|_| Error::invalid("not base64"))?;
        let c = self.conns.get_mut(&conn).ok_or_else(Error::busy)?;
        // one MAC per exchange
        let (generation, keys) =
            c.pake.take().ok_or_else(|| Error::invalid("code.pake comes first"))?;
        if generation != self.codes.generation() || self.codes.live(now).is_none() {
            return Err(expired());
        }
        let right = keys.check(&theirs);
        if self.codes.tried(right, now) {
            self.hide_card();
        }
        if !right {
            return Err(Error::new(Code::Forbidden, "wrong code").because(reason::WRONG_CODE));
        }
        Ok(json!(Confirm { mac: B64.encode(keys.mine()) }))
    }

    /// The code was right: setup on a device never claimed, else guest.
    pub(super) fn proven(&mut self, conn: u64) {
        let Some((id, name)) = self.conns.get(&conn).map(|c| (c.id.clone(), c.name.clone())) else {
            return;
        };
        if self.setup_possible_ever() {
            // one setup phone: the last to type a code
            if let Some((old, _)) = self.setup.replace((id.clone(), name)) {
                if old != id {
                    self.close_phone(&old);
                }
            }
            self.set_role(conn, Role::Setup);
        } else if self.guests_allowed() {
            self.guests.insert(id, name);
            self.set_role(conn, Role::Guest);
        }
    }

    pub(super) fn hide_card(&mut self) {
        self.card.clear();
        self.to_shell(FromLink::Code(None));
    }

    /// A connection that was waiting at the card is gone.
    pub(super) fn leave_card(&mut self, conn: u64) {
        let before = self.card.len();
        self.card.retain(|c| *c != conn);
        if before > 0 && self.card.is_empty() {
            self.to_shell(FromLink::Code(None));
        }
    }

    pub(super) fn code_dismissed(&mut self, now: Instant) {
        self.codes.dismiss(now);
        self.card.clear();
    }

    /// The shell says whether there is a passcode and whether Setup is finished.
    pub(super) fn session_state(&mut self, passcode: bool, setup_done: bool) {
        self.passcode = passcode;
        self.setup_done = setup_done;
        if setup_done && !self.store.claimed() {
            self.claim();
        }
        if !self.guests_allowed() {
            let guests: Vec<String> = self.guests.drain().map(|g| g.0).collect();
            for id in guests {
                self.close_phone(&id);
            }
            self.end_pairing();
        }
    }

    /// Setup finished (with or without a phone): the setup phone becomes the companion, and from
    /// now on a code only makes guests.
    fn claim(&mut self) {
        self.store.claim();
        let Some((id, name)) = self.setup.take() else { return };
        if !self.store.add(&id, &name, store::now()) {
            return;
        }
        eprintln!("taunus-linkd: the setup phone is the companion");
        self.update_wanted();
        let conns: Vec<u64> =
            self.conns.iter().filter(|(_, c)| c.id == id).map(|(n, _)| *n).collect();
        for conn in conns {
            self.set_role(conn, Role::Companion);
        }
    }
}
