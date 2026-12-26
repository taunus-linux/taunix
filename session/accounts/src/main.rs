//! taunus-accountsd: keeps the online accounts (see the crate docs), syncs the calendars every
//! 15 minutes into a local cache, and answers assistant questions.
//!
//! Socket $XDG_RUNTIME_DIR/taunus-accountsd.sock, JSON lines. Every client gets the state
//! `{"accounts":[...],"login":{...}|null,"syncing":bool}` on connecting and after each change, and
//! `{"events_changed":true}` after a sync. Requests (optional `"rid"` is echoed in the reply
//! `{"reply":rid, ...}`):
//! `{"add":{kind,name,url,user,secret,model}}` → `{"added":id}` | `{"error":..}` (checked first),
//! `{"remove":id}`, `{"calendar":{"account":id,"cal":id,"on":bool}}`, `{"sync":true}`,
//! `{"events":{"from":ms,"to":ms}}` → `{"events":[...]}`,
//! `{"login":"microsoft"|"google"|"cancel"}` (Microsoft: device code; Google: the page to show in
//! `login.url` while `login.stage` is "browser"; progress in the state's `login`),
//! The state's `assistant` names the account kind that answers questions ("claude", "ollama",
//! "homeassistant", "" = the model on the device), from the accounts and settings.json
//! `assistant_backend`.
//! With `"stream":true`, replies before the final one show the work: `{"delta":".."}` (a piece of
//! the answer; Ollama), `{"thinking":".."}` (of the reasoning), `{"tool":{"name","input"}}` (a tool
//! it uses), `{"tool_result":{"text","error"}}` (what it gave). Ollama is asked not to think.
//! `{"models":id}` (Ollama) → `{"models":[{"name","tools":bool}]}` | `{"error":..}`,
//! `{"set_model":{"account":id,"model":".."}}`.
//! `{"ask":"question"}` → `{"answer":".."}` | `{"error":..}`, `{"forget":true}` (new conversation);
//! with `"conversation":[{role,content}]` (Chat) the question continues that one instead of the
//! shared recent one. Disconnecting cancels the questions still open (no further tools run).
taunus_i18n::load!();
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use taunus_accounts::*;

mod ask;
mod cache;
mod check;
mod convo;
mod events;
mod login;
mod requests;
mod server;
mod sync;

const SYNC_EVERY_MS: i64 = 15 * 60_000;
/// a follow-up question within this time continues the conversation
const CONVERSATION_MS: i64 = 5 * 60_000;

enum Ev {
    Client(UnixStream),
    Msg(u64, Value),
    Gone(u64),
    /// (refresh token the sync started with, the account after it, the result)
    Synced(Vec<(String, Account, Result<Fetched, String>)>),
    Checked(u64, Value, Result<Account, String>),
    Login(Value),
    /// (sign-in generation, kind, result)
    LoginDone(u64, &'static str, Result<Account, String>),
    Answer(u64, Value, Result<String, String>, Vec<Value>),
    /// a reply worked out in a thread
    Reply(u64, Value, Value),
    /// debug builds: the Ollama server on the computer (None: none there)
    Ollama(Option<(String, String)>),
}

struct Daemon {
    store: Store,
    events: Vec<Event>,
    clients: HashMap<u64, UnixStream>,
    tx: Sender<Ev>,
    syncing: bool,
    resync: bool,
    last_sync: i64,
    login: Value,
    login_gen: Arc<AtomicU64>,
    history: Vec<Value>,
    /// which assistant `history` is in the form of
    history_kind: String,
    asked_ms: i64,
    /// the id of the client that connected last
    last_cid: u64,
    /// clients that asked something: set when they leave, which cancels their questions
    asking: HashMap<u64, Arc<AtomicBool>>,
}

fn send(s: &mut UnixStream, v: &Value) -> bool {
    let mut line = v.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).is_ok()
}

impl Daemon {
    fn new(tx: Sender<Ev>) -> Daemon {
        Daemon {
            store: Store::load(),
            events: cache::load(),
            clients: HashMap::new(),
            tx,
            syncing: false,
            resync: false,
            last_sync: 0,
            login: Value::Null,
            login_gen: Arc::new(AtomicU64::new(0)),
            history: vec![],
            history_kind: String::new(),
            asked_ms: 0,
            last_cid: 0,
            asking: HashMap::new(),
        }
    }

    fn state(&self) -> Value {
        json!({
            "assistant": self.assistant(),
            "accounts": self.store.accounts.iter().map(|a| a.public()).collect::<Vec<_>>(),
            "login": self.login,
            "syncing": self.syncing,
            "microsoft_ready": !self.store.ms_client_id().is_empty(),
        })
    }

    fn broadcast(&mut self, v: &Value) {
        self.clients.retain(|_, s| send(s, v));
    }

    fn changed(&mut self) {
        let st = self.state();
        self.broadcast(&st);
    }

    pub(crate) fn reply(&mut self, cid: u64, req: &Value, mut v: Value) {
        v["reply"] = req.get("rid").cloned().unwrap_or(Value::Null);
        if let Some(s) = self.clients.get_mut(&cid) {
            if !send(s, &v) {
                self.clients.remove(&cid);
            }
        }
    }
}

fn main() {
    // the lock first: two copies started together both see no socket
    let _lock = match taunus_core::paths::only_instance("taunus-accountsd") {
        Ok(Some(l)) => l,
        Ok(None) => {
            eprintln!("taunus-accountsd: already running");
            return;
        }
        Err(e) => {
            eprintln!("taunus-accountsd: lock: {e}");
            std::process::exit(1);
        }
    };
    let Some(listener) = server::bind() else { return };
    let (tx, rx) = channel::<Ev>();
    server::accept(listener, tx.clone());
    let mut d = Daemon::new(tx.clone());
    if taunus_core::DEBUG_BUILD {
        ask::watch_ollama(tx);
    }
    loop {
        if now_ms() - d.last_sync >= SYNC_EVERY_MS {
            d.sync();
        }
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(ev) => d.on_event(ev),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}
