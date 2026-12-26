//! Syncing the calendars in a thread, and taking in what it found.
use crate::{Daemon, Ev};
use serde_json::json;
use taunus_accounts::*;

impl Daemon {
    pub(crate) fn sync(&mut self) {
        if self.syncing {
            self.resync = true;
            return;
        }
        let accounts: Vec<Account> =
            self.store.accounts.iter().filter(|a| a.has_calendar()).cloned().collect();
        self.last_sync = now_ms();
        if accounts.is_empty() {
            if !self.events.is_empty() {
                self.events.clear();
                self.save_cache();
                self.broadcast(&json!({"events_changed": true}));
            }
            return;
        }
        self.syncing = true;
        self.changed();
        let tx = self.tx.clone();
        let clients = self.store.clients();
        std::thread::spawn(move || {
            let (from, to) = window(now_ms());
            let out = accounts
                .into_iter()
                .map(|mut a| {
                    let started = a.refresh.clone();
                    let r = taunus_accounts::sync(&mut a, &clients, from, to);
                    (started, a, r)
                })
                .collect();
            let _ = tx.send(Ev::Synced(out));
        });
    }

    pub(crate) fn synced(&mut self, out: Vec<(String, Account, Result<Fetched, String>)>) {
        self.syncing = false;
        for (started, a, r) in out {
            // removed while syncing
            let Some(cur) = self.store.get(a.id) else { continue };
            let keep_on: Vec<(String, bool)> =
                cur.calendars.iter().map(|c| (c.id.clone(), c.on)).collect();
            // signed in again while syncing: the new tokens stay (else the sync's, which may have
            // been refreshed)
            let tokens = if cur.refresh == started {
                (a.secret.clone(), a.refresh.clone(), a.expires_ms)
            } else {
                (cur.secret.clone(), cur.refresh.clone(), cur.expires_ms)
            };
            match r {
                Ok(f) => {
                    *cur = a.clone();
                    // a toggle made during the sync wins
                    for c in &mut cur.calendars {
                        if let Some((_, on)) = keep_on.iter().find(|(id, _)| *id == c.id) {
                            c.on = *on;
                        }
                    }
                    // calendars that could not be read keep their events
                    self.events.retain(|e| {
                        e.account != a.id || f.failed.iter().any(|(id, _)| *id == e.cal)
                    });
                    let on: Vec<String> =
                        cur.calendars.iter().filter(|c| c.on).map(|c| c.id.clone()).collect();
                    self.events.extend(f.events.into_iter().filter(|e| on.contains(&e.cal)));
                }
                Err(e) => {
                    eprintln!("taunus-accountsd: sync {} {}: {e}", a.kind, a.name);
                    // keep the old events: offline is no reason to empty the calendar
                    cur.status = e;
                }
            }
            (cur.secret, cur.refresh, cur.expires_ms) = tokens;
        }
        self.events.sort_by_key(|e| e.start_ms);
        self.store.save();
        self.save_cache();
        self.changed();
        self.broadcast(&json!({"events_changed": true}));
        if std::mem::take(&mut self.resync) {
            self.sync();
        }
    }
}
