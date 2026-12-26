//! What arrives in the main loop: clients and the results of the threads.
use crate::{Daemon, Ev};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use taunus_accounts::*;

impl Daemon {
    pub(crate) fn on_event(&mut self, ev: Ev) {
        match ev {
            Ev::Client(s) => self.add_client(s),
            Ev::Msg(cid, v) => self.handle(cid, v),
            Ev::Gone(cid) => {
                self.clients.remove(&cid);
                if let Some(gone) = self.asking.remove(&cid) {
                    gone.store(true, Ordering::Relaxed);
                }
            }
            Ev::Synced(out) => self.synced(out),
            Ev::Checked(cid, req, r) => self.checked(cid, req, r),
            Ev::Login(v) => self.login_progress(v),
            Ev::LoginDone(gen, kind, r) => self.login_done(gen, kind, r),
            Ev::Ollama(found) => self.ollama_seen(found),
            Ev::Reply(cid, req, v) => self.reply(cid, &req, v),
            Ev::Answer(cid, req, r, history) => self.answered(cid, req, r, history),
        }
    }

    /// A new account passed its check: it is added.
    fn checked(&mut self, cid: u64, req: Value, r: Result<Account, String>) {
        let a = match r {
            Ok(a) => a,
            Err(e) => return self.reply(cid, &req, json!({"error": e})),
        };
        if a.kind == "ollama" && a.url == ollama::AUTO {
            self.store.accounts.retain(|o| !(o.kind == "ollama" && o.url == ollama::AUTO));
            self.store.ollama_auto_off = false;
        }
        let id = self.store.add(a);
        self.store.save();
        self.changed();
        self.reply(cid, &req, json!({"added": id}));
        self.sync();
    }

    fn login_progress(&mut self, v: Value) {
        if v["gen"].as_u64() == Some(self.login_gen.load(Ordering::SeqCst)) && !self.login.is_null()
        {
            self.login = v;
            self.changed();
        }
    }

    fn login_done(&mut self, gen: u64, kind: &'static str, r: Result<Account, String>) {
        // cancelled or restarted meanwhile
        if self.login.is_null() || gen != self.login_gen.load(Ordering::SeqCst) {
            return;
        }
        let a = match r {
            Ok(a) => a,
            Err(e) => {
                self.login = json!({"kind":kind,"stage":"error","error":e});
                self.changed();
                return;
            }
        };
        // signing in again replaces the old account of the same address
        let old = self.store.accounts.iter_mut().find(|o| o.kind == kind && o.name == a.name);
        if let Some(old) = old {
            old.secret = a.secret;
            old.refresh = a.refresh;
            old.expires_ms = a.expires_ms;
            old.status.clear();
        } else {
            self.store.add(a);
        }
        self.store.save();
        self.login = json!({"kind":kind,"stage":"done"});
        self.changed();
        self.sync();
    }

    /// The assistant's final reply; voice's conversation is kept for a follow-up.
    fn answered(&mut self, cid: u64, req: Value, r: Result<String, String>, history: Vec<Value>) {
        let shared = req.get("conversation").is_none();
        if shared {
            self.history = history;
        }
        match r {
            Ok(a) => self.reply(cid, &req, json!({"answer": a})),
            Err(e) => {
                if shared {
                    self.history.clear();
                }
                self.reply(cid, &req, json!({"error": e}))
            }
        }
    }
}
