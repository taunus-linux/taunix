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
//! `{"login":"microsoft"|"google"|"cancel"}` (Microsoft: device code; Google: the page to show in `login.url`
//! while `login.stage` is "browser"; progress in the state's `login`),
//! The state's `assistant` names the account kind that answers questions ("claude", "ollama", "homeassistant",
//! "" = the model on the device), from the accounts and settings.json `assistant_backend`.
//! With `"stream":true`, replies before the final one show the work: `{"delta":".."}` (a piece of the answer; Ollama),
//! `{"thinking":".."}` (of the reasoning), `{"tool":{"name","input"}}` (a tool it uses), `{"tool_result":{"text","error"}}` (what it gave). Ollama is asked
//! not to think.
//! `{"models":id}` (Ollama) → `{"models":[{"name","tools":bool}]}` | `{"error":..}`,
//! `{"set_model":{"account":id,"model":".."}}`.
//! `{"ask":"question"}` → `{"answer":".."}` | `{"error":..}`, `{"forget":true}` (new conversation); with
//! `"conversation":[{role,content}]` (Chat) the question continues that one instead of the shared recent one.
taunus_i18n::load!();
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use taunus_accounts::*;

mod ask;
mod convo;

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

fn cache_file() -> std::path::PathBuf {
    taunus_core::paths::cache_dir().join("calendar-events.json")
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
}

fn send(s: &mut UnixStream, v: &Value) -> bool {
    let mut line = v.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).is_ok()
}

impl Daemon {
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

    fn save_cache(&self) {
        let p = cache_file();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        if let Ok(b) = serde_json::to_vec(&self.events) {
            let _ = taunus_core::paths::write_atomic(&p, &b, Some(0o600));
        }
    }

    fn sync(&mut self) {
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

    fn synced(&mut self, out: Vec<(String, Account, Result<Fetched, String>)>) {
        self.syncing = false;
        for (started, a, r) in out {
            // removed while syncing
            let Some(cur) = self.store.get(a.id) else { continue };
            let keep_on: Vec<(String, bool)> =
                cur.calendars.iter().map(|c| (c.id.clone(), c.on)).collect();
            // signed in again while syncing: the new tokens stay (else the sync's, which may have been refreshed)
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

    fn check(&mut self, cid: u64, req: Value, mut a: Account) {
        let tx = self.tx.clone();
        let clients = self.store.clients();
        std::thread::spawn(move || {
            let r = (|| -> Result<Account, String> {
                if !KINDS.contains(&a.kind.as_str()) {
                    return Err("Unknown account type.".into());
                }
                match a.kind.as_str() {
                    "homeassistant" => {
                        a.url = clean_url(&a.url).trim_end_matches('/').to_string();
                        let name = assist::ha_check(&agent(), &a.url, &a.secret)?;
                        if a.name.is_empty() {
                            a.name = name;
                        }
                    }
                    "ollama" => {
                        // debug builds: no address = the computer (found again whenever it changes)
                        a.url = if taunus_core::DEBUG_BUILD
                            && matches!(a.url.trim(), "" | ollama::AUTO)
                        {
                            ollama::AUTO.into()
                        } else {
                            ollama::clean(&a.url)?
                        };
                        let (_, pick) = ollama::check(&ollama::resolve(&a.url)?)?;
                        if a.model.is_empty() {
                            a.model = pick;
                        }
                        if a.name.is_empty() {
                            a.name = if a.url == ollama::AUTO {
                                "This computer".into()
                            } else {
                                a.url.split("://").nth(1).unwrap_or(&a.url).to_string()
                            };
                        }
                    }
                    "claude" => {
                        assist::claude_check(&a.secret)?;
                        if a.name.is_empty() {
                            a.name = "Claude".into();
                        }
                    }
                    "microsoft" | "google" => return Err("Use the sign-in.".into()),
                    _ => {
                        let (from, to) = window(now_ms());
                        taunus_accounts::sync(&mut a, &clients, from, to)?;
                        if a.name.is_empty() {
                            a.name = match a.kind.as_str() {
                                "icloud" | "caldav" => a.user.clone(),
                                _ => a
                                    .calendars
                                    .first()
                                    .map(|c| c.name.clone())
                                    .unwrap_or_else(|| "Calendar".into()),
                            };
                        }
                    }
                }
                Ok(a)
            })();
            let _ = tx.send(Ev::Checked(cid, req, r));
        });
    }

    /// Google: the browser widget shows Google's sign-in page; the answer comes back to a listener on localhost.
    fn google_login_start(&mut self) {
        let client = google::Client::built_in();
        let gen = self.login_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let cur = self.login_gen.clone();
        self.login = json!({"kind":"google","stage":"starting"});
        self.changed();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if !client.ready() {
                let _ = tx.send(Ev::LoginDone(
                    gen,
                    "google",
                    Err("This build has no Google sign-in.".into()),
                ));
                return;
            }
            let ag = agent();
            let ep = google::Endpoints::google();
            let flow = match google::begin(&ep, &client.id) {
                Ok(f) => f,
                Err(e) => {
                    let _ = tx.send(Ev::LoginDone(gen, "google", Err(e)));
                    return;
                }
            };
            let _ = tx.send(Ev::Login(
                json!({"kind":"google","stage":"browser","url":flow.url,"gen":gen}),
            ));
            let code = match flow
                .wait(|| cur.load(Ordering::SeqCst) != gen, Duration::from_secs(15 * 60))
            {
                google::Wait::Code(c) => c,
                google::Wait::Cancelled => return,
                google::Wait::Denied(_) => {
                    let _ =
                        tx.send(Ev::LoginDone(gen, "google", Err("Sign-in was declined.".into())));
                    return;
                }
                google::Wait::Timeout => {
                    let _ = tx.send(Ev::LoginDone(
                        gen,
                        "google",
                        Err("Sign-in took too long. Try again.".into()),
                    ));
                    return;
                }
            };
            let _ = tx.send(Ev::Login(json!({"kind":"google","stage":"finishing","gen":gen})));
            let r = (|| {
                let (access, refresh, expires_ms) =
                    google::exchange(&ag, &ep, &client, &flow, &code)?;
                let name = google::email(&ag, &ep, &access).unwrap_or_else(|_| "Google".into());
                Ok(Account {
                    kind: "google".into(),
                    name,
                    secret: access,
                    refresh,
                    expires_ms,
                    ..Default::default()
                })
            })();
            let _ = tx.send(Ev::LoginDone(gen, "google", r));
        });
    }

    fn login_start(&mut self) {
        let cid = self.store.ms_client_id();
        let gen = self.login_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let cur = self.login_gen.clone();
        self.login = json!({"kind":"microsoft","stage":"starting"});
        self.changed();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let ag = agent();
            let dc = match graph::device_start(&ag, &cid) {
                Ok(d) => d,
                Err(e) => {
                    let _ = tx.send(Ev::LoginDone(gen, "microsoft", Err(e)));
                    return;
                }
            };
            let until = now_ms() + dc.expires_in.max(60) as i64 * 1000;
            let _ = tx.send(Ev::Login(json!({"kind":"microsoft","stage":"code","code":dc.user_code,"url":dc.verification_uri,"until":until,"gen":gen})));
            let mut wait = dc.interval.max(1);
            loop {
                std::thread::sleep(Duration::from_secs(wait));
                if now_ms() > until {
                    let _ = tx.send(Ev::LoginDone(
                        gen,
                        "microsoft",
                        Err("The code expired. Try again.".into()),
                    ));
                    return;
                }
                // cancelled or restarted
                if cur.load(Ordering::SeqCst) != gen {
                    return;
                }
                match graph::device_poll(&ag, &cid, &dc.device_code) {
                    graph::Poll::Pending => {}
                    graph::Poll::SlowDown => wait += 5,
                    graph::Poll::Failed(e) => {
                        let _ = tx.send(Ev::LoginDone(gen, "microsoft", Err(e)));
                        return;
                    }
                    graph::Poll::Done { access, refresh, expires_ms } => {
                        let name = graph::me(&ag, &access).unwrap_or_else(|_| "Microsoft".into());
                        let a = Account {
                            kind: "microsoft".into(),
                            name,
                            secret: access,
                            refresh,
                            expires_ms,
                            ..Default::default()
                        };
                        let _ = tx.send(Ev::LoginDone(gen, "microsoft", Ok(a)));
                        return;
                    }
                }
            }
        });
    }

    fn handle(&mut self, cid: u64, req: Value) {
        if let Some(a) = req.get("add") {
            match serde_json::from_value::<Account>(
                json!({"id":0,"kind":a["kind"],"name":a["name"].as_str().unwrap_or(""),
                "url":a["url"].as_str().unwrap_or(""),"user":a["user"].as_str().unwrap_or("").trim(),"secret":a["secret"].as_str().unwrap_or("").trim(),
                "model":a["model"].as_str().unwrap_or("")}),
            ) {
                Ok(acc) => self.check(cid, req.clone(), acc),
                Err(e) => self.reply(cid, &req, json!({"error": e.to_string()})),
            }
        } else if let Some(id) = req.get("models").and_then(|v| v.as_u64()) {
            self.ollama_models(cid, req.clone(), id);
        } else if let Some(m) = req.get("set_model") {
            self.set_model(m["account"].as_u64().unwrap_or(0), m["model"].as_str().unwrap_or(""));
        } else if let Some(id) = req.get("remove").and_then(|v| v.as_u64()) {
            if self
                .store
                .accounts
                .iter()
                .any(|a| a.id == id && a.kind == "ollama" && a.url == ollama::AUTO)
            {
                self.store.ollama_auto_off = true;
            }
            self.store.accounts.retain(|a| a.id != id);
            self.events.retain(|e| e.account != id);
            self.store.save();
            self.save_cache();
            self.changed();
            self.broadcast(&json!({"events_changed": true}));
        } else if let Some(c) = req.get("calendar") {
            let (id, cal, on) = (
                c["account"].as_u64().unwrap_or(0),
                c["cal"].as_str().unwrap_or(""),
                c["on"].as_bool().unwrap_or(true),
            );
            if let Some(a) = self.store.get(id) {
                if let Some(x) = a.calendars.iter_mut().find(|x| x.id == cal) {
                    x.on = on;
                }
                if !on {
                    self.events.retain(|e| !(e.account == id && e.cal == cal));
                    self.broadcast(&json!({"events_changed": true}));
                }
                self.store.save();
                self.changed();
                if on {
                    self.sync();
                }
            }
        } else if req.get("sync").is_some() {
            self.sync();
        } else if let Some(r) = req.get("events") {
            let (from, to) =
                (r["from"].as_i64().unwrap_or(0), r["to"].as_i64().unwrap_or(i64::MAX));
            let ev: Vec<&Event> =
                self.events.iter().filter(|e| e.start_ms < to && e.end_ms > from).collect();
            let v = json!({"events": ev});
            self.reply(cid, &req, v);
        } else if let Some(l) = req.get("login").and_then(|v| v.as_str()) {
            if l == "microsoft" {
                self.login_start();
            } else if l == "google" {
                self.google_login_start();
            } else {
                self.login_gen.fetch_add(1, Ordering::SeqCst);
                self.login = Value::Null;
                self.changed();
            }
        } else if let Some(q) = req.get("ask").and_then(|v| v.as_str()) {
            self.ask(cid, req.clone(), q.to_string());
        } else if req.get("forget").is_some() {
            self.history.clear();
        } else if req.get("state").is_some() {
            let st = self.state();
            self.reply(cid, &req, st);
        }
    }
}

fn main() {
    let path = socket();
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
    if UnixStream::connect(&path).is_ok() {
        eprintln!("taunus-accountsd: already running");
        return;
    }
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-accountsd: {}: {e}", path.display());
            std::process::exit(1);
        }
    };
    let (tx, rx) = channel::<Ev>();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                // a client that stops reading is dropped (its write fails) instead of stopping us
                let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(500)));
                if tx.send(Ev::Client(s)).is_err() {
                    break;
                }
            }
        });
    }
    let events = std::fs::read(cache_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut d = Daemon {
        store: Store::load(),
        events,
        clients: HashMap::new(),
        tx: tx.clone(),
        syncing: false,
        resync: false,
        last_sync: 0,
        login: Value::Null,
        login_gen: Arc::new(AtomicU64::new(0)),
        history: vec![],
        history_kind: String::new(),
        asked_ms: 0,
    };
    if taunus_core::DEBUG_BUILD {
        ask::watch_ollama(tx.clone());
    }
    let mut next_cid = 0u64;
    loop {
        if now_ms() - d.last_sync >= SYNC_EVERY_MS {
            d.sync();
        }
        let ev = match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match ev {
            Ev::Client(mut s) => {
                next_cid += 1;
                let cid = next_cid;
                if !send(&mut s, &d.state()) {
                    continue;
                }
                let Ok(r) = s.try_clone() else { continue };
                d.clients.insert(cid, s);
                let tx = tx.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(r).lines().map_while(Result::ok) {
                        if let Ok(v) = serde_json::from_str::<Value>(&line) {
                            if tx.send(Ev::Msg(cid, v)).is_err() {
                                return;
                            }
                        }
                    }
                    let _ = tx.send(Ev::Gone(cid));
                });
            }
            Ev::Msg(cid, v) => d.handle(cid, v),
            Ev::Gone(cid) => {
                d.clients.remove(&cid);
            }
            Ev::Synced(out) => d.synced(out),
            Ev::Checked(cid, req, r) => match r {
                Ok(a) => {
                    if a.kind == "ollama" && a.url == ollama::AUTO {
                        d.store.accounts.retain(|o| !(o.kind == "ollama" && o.url == ollama::AUTO));
                        d.store.ollama_auto_off = false;
                    }
                    let id = d.store.add(a);
                    d.store.save();
                    d.changed();
                    d.reply(cid, &req, json!({"added": id}));
                    d.sync();
                }
                Err(e) => d.reply(cid, &req, json!({"error": e})),
            },
            Ev::Login(v) => {
                if v["gen"].as_u64() == Some(d.login_gen.load(Ordering::SeqCst))
                    && !d.login.is_null()
                {
                    d.login = v;
                    d.changed();
                }
            }
            Ev::LoginDone(gen, kind, r) => {
                // cancelled or restarted meanwhile
                if d.login.is_null() || gen != d.login_gen.load(Ordering::SeqCst) {
                    continue;
                }
                match r {
                    Ok(a) => {
                        // signing in again replaces the old account of the same address
                        if let Some(old) =
                            d.store.accounts.iter_mut().find(|o| o.kind == kind && o.name == a.name)
                        {
                            old.secret = a.secret;
                            old.refresh = a.refresh;
                            old.expires_ms = a.expires_ms;
                            old.status.clear();
                        } else {
                            d.store.add(a);
                        }
                        d.store.save();
                        d.login = json!({"kind":kind,"stage":"done"});
                        d.changed();
                        d.sync();
                    }
                    Err(e) => {
                        d.login = json!({"kind":kind,"stage":"error","error":e});
                        d.changed();
                    }
                }
            }
            Ev::Ollama(found) => d.ollama_seen(found),
            Ev::Reply(cid, req, v) => d.reply(cid, &req, v),
            Ev::Answer(cid, req, r, history) => {
                if req.get("conversation").is_none() {
                    d.history = history;
                }
                match r {
                    Ok(a) => d.reply(cid, &req, json!({"answer": a})),
                    Err(e) => {
                        if req.get("conversation").is_none() {
                            d.history.clear();
                        }
                        d.reply(cid, &req, json!({"error": e}))
                    }
                }
            }
        }
    }
}
