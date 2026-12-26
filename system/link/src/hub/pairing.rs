//! Pairing: a phone becomes a companion once the passcode was entered for it on the device.
use super::{Hub, Pairing};
use crate::store;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use taunus_companion_ipc::{FromLink, PairCard, PAIR_PURPOSE};
use taunus_companion_proto::api::PairFailed;
use taunus_companion_proto::error::reason;
use taunus_companion_proto::{Code, Error, Role, ToPhone};

const PAIR_TIME: Duration = Duration::from_secs(120);

impl Hub {
    pub(super) fn pair_request(
        &mut self,
        conn: u64,
        p: Value,
        now: Instant,
    ) -> Result<Value, Error> {
        let name = p.get("name").and_then(Value::as_str).map(super::clean_name);
        if !self.guests_allowed() {
            return Err(Error::new(Code::Forbidden, "set a passcode on the device first")
                .because(reason::NO_PASSCODE));
        }
        if self.pairing.is_some() {
            return Err(Error::busy());
        }
        let c = self.conns.get_mut(&conn).ok_or_else(Error::busy)?;
        if let Some(n) = name {
            c.name = n;
        }
        let (id, name) = (c.id.clone(), c.name.clone());
        // the proof answers this phone and this request only
        let mut random = [0u8; 32];
        getrandom::getrandom(&mut random).map_err(|_| Error::failed("no random numbers"))?;
        let nonce = hex::encode(
            Sha256::new()
                .chain_update(b"taunus-pair")
                .chain_update(id.as_bytes())
                .chain_update(random)
                .finalize(),
        );
        if !self.to_shell(FromLink::Pair(Some(PairCard { conn, name, nonce: nonce.clone() }))) {
            return Err(Error::failed("the device is not ready"));
        }
        self.pairing = Some(Pairing { conn, nonce, until: now + PAIR_TIME });
        Ok(json!({}))
    }

    pub(super) fn end_pairing(&mut self) {
        if self.pairing.take().is_some() {
            self.to_shell(FromLink::Pair(None));
        }
    }

    pub(super) fn fail_pairing(&mut self, why: &str) {
        let Some(conn) = self.pairing.as_ref().map(|p| p.conn) else { return };
        self.end_pairing();
        self.send(conn, &ToPhone::event("pair.failed", PairFailed { reason: why.into() }));
    }

    /// The shell's proof that the passcode was entered for this pairing.
    pub(super) fn pair_token(&mut self, conn: u64, token: &str) {
        let Some(nonce) = self.pairing.as_ref().filter(|p| p.conn == conn).map(|p| p.nonce.clone())
        else {
            return;
        };
        match self.check_token(token, &nonce) {
            Ok(()) => self.paired(conn),
            Err(e) => {
                eprintln!("taunus-linkd: pairing proof refused: {e}");
                self.fail_pairing("failed");
            }
        }
    }

    fn check_token(&self, token: &str, nonce: &str) -> Result<(), String> {
        let key = std::fs::read_to_string(&self.settings.authd_key).map_err(|e| e.to_string())?;
        let key: [u8; 32] =
            hex::decode(key.trim()).ok().and_then(|k| k.try_into().ok()).ok_or("bad public key")?;
        let proof = taunus_core::attest::verify_with(
            &key,
            token,
            PAIR_PURPOSE,
            nonce,
            taunus_core::attest::now(),
        )?;
        if proof.uid != crate::SESSION_UID {
            return Err("the proof was made for another user".into());
        }
        Ok(())
    }

    /// Debug builds without a passcode: a tap on the device is enough, as for tdt.
    pub(super) fn pair_tap(&mut self, conn: u64) {
        if taunus_core::DEBUG_BUILD
            && !self.passcode
            && self.pairing.as_ref().is_some_and(|p| p.conn == conn)
        {
            self.paired(conn);
        }
    }

    fn paired(&mut self, conn: u64) {
        self.end_pairing();
        let Some((id, name)) = self.conns.get(&conn).map(|c| (c.id.clone(), c.name.clone())) else {
            return;
        };
        if !self.store.add(&id, &name, store::now()) {
            self.send(conn, &ToPhone::event("pair.failed", PairFailed { reason: "failed".into() }));
            return;
        }
        eprintln!("taunus-linkd: a phone was paired");
        self.guests.remove(&id);
        self.update_wanted();
        self.set_role(conn, Role::Companion);
    }
}
