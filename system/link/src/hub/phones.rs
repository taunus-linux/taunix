//! The remembered phones: listing, removal, phone access, expiry.
use super::*;
use crate::store;

impl Hub {
    /// Companions and the guests of this run, for Settings and `phones.list`.
    pub fn phones(&self, asking: Option<&str>) -> Vec<Phone> {
        let connected = |id: &str| self.conns.values().any(|c| c.id == id);
        let mut v: Vec<Phone> = self
            .store
            .companions()
            .iter()
            .map(|c| Phone {
                id: c.id.clone(),
                name: c.name.clone(),
                role: Role::Companion,
                added: c.added,
                last_seen: c.last_seen,
                connected: connected(&c.id),
                this: asking == Some(c.id.as_str()),
            })
            .collect();
        for (id, name) in &self.guests {
            let now = store::now();
            v.push(Phone {
                id: id.clone(),
                name: name.clone(),
                role: Role::Guest,
                added: now,
                last_seen: now,
                connected: connected(id),
                this: asking == Some(id.as_str()),
            });
        }
        v
    }

    /// Forget a phone and cut it off at once.
    pub fn remove(&mut self, id: &str) -> bool {
        let companion = self.store.remove(id);
        let guest = self.guests.remove(id).is_some();
        let setup = self.setup.as_ref().is_some_and(|s| s.0 == id);
        if setup {
            self.setup = None;
        }
        self.close_phone(id);
        self.update_wanted();
        companion || guest || setup
    }

    pub fn set_access(&mut self, on: bool) {
        self.store.set_access(on);
        if !on {
            let all: Vec<u64> = self.conns.keys().copied().collect();
            for conn in all {
                self.close(conn);
            }
            self.hide_card();
        }
        self.update_wanted();
    }

    /// Once a second.
    pub fn tick(&mut self, now: Instant) {
        if self.codes.expired(now) {
            self.hide_card();
        }
        if self.pairing.as_ref().is_some_and(|p| p.until <= now) {
            self.fail_pairing("timeout");
        }
    }

    /// Once an hour.
    pub fn expire(&mut self, now: u64) {
        for id in self.store.expire(now) {
            eprintln!("taunus-linkd: a phone unused for 180 days is removed");
            self.close_phone(&id);
        }
        self.update_wanted();
    }
}
