//! The assistant side of taunus-accountsd: which account answers (`assistant`), asking it, and (debug builds) the
//! Ollama server on the computer.
use crate::{send, Daemon, Ev, CONVERSATION_MS};
use serde_json::{json, Value};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::Sender;
use std::time::Duration;
use taunus_accounts::*;
use taunus_skills_api::honest;

struct Snapshot {
    events: Vec<Event>,
    home: Option<(String, String)>,
}

impl assist::Tools for Snapshot {
    fn events(&mut self, from: i64, to: i64) -> Vec<Event> {
        self.events.iter().filter(|e| e.start_ms < to && e.end_ms > from).cloned().collect()
    }
    fn clock(&mut self, req: Value) -> Result<(), String> {
        let path = taunus_core::paths::runtime_dir().join("taunus-clockd.sock");
        let mut s = UnixStream::connect(path)
            .map_err(|_| "The clock service is not running.".to_string())?;
        if send(&mut s, &req) {
            Ok(())
        } else {
            Err("The clock service did not take it.".into())
        }
    }
    fn home(&self) -> Option<(String, String)> {
        self.home.clone()
    }
}

impl Daemon {
    /// The kind of account that answers questions (Settings: "Use … for the assistant").
    pub fn assistant(&self) -> &'static str {
        let claude = self.store.of_kind("claude").is_some();
        let ollama = self.store.ollama().is_some();
        let home = self.store.of_kind("homeassistant").is_some();
        match taunus_core::settings::Settings::load().assistant_backend() {
            "local" => "",
            "claude" if claude => "claude",
            "ollama" if ollama => "ollama",
            _ if claude => "claude",
            _ if ollama => "ollama",
            _ if home => "homeassistant",
            _ => "",
        }
    }

    /// Debug builds: the Ollama server on the computer comes and goes; its account is added once (unless the user
    /// removed it) and says whether it is there.
    pub fn ollama_seen(&mut self, found: Option<(String, String)>) {
        let status = if found.is_some() {
            String::new()
        } else {
            "Not running on the computer right now.".to_string()
        };
        if let Some(a) =
            self.store.accounts.iter_mut().find(|a| a.kind == "ollama" && a.url == ollama::AUTO)
        {
            if a.status != status {
                a.status = status;
                self.store.save();
                self.changed();
            }
        } else if let (Some((_, model)), false) = (found, self.store.ollama_auto_off) {
            eprintln!("taunus-accountsd: Ollama found on the computer ({model})");
            let a = Account {
                kind: "ollama".into(),
                name: "This computer".into(),
                url: ollama::AUTO.into(),
                model,
                ..Default::default()
            };
            self.store.add(a);
            self.store.save();
            self.changed();
        }
    }

    pub fn ask(&mut self, cid: u64, req: Value, q: String) {
        let kind = self.assistant();
        let claude = self.store.of_kind("claude").cloned();
        let ollama = self.store.ollama().cloned();
        let home = self.store.of_kind("homeassistant").map(|a| (a.url.clone(), a.secret.clone()));
        // Claude's and Ollama's conversations differ in form
        if self.history_kind != kind {
            self.history.clear();
            self.history_kind = kind.to_string();
        }
        // Chat brings its own conversation (earlier turns and their tool calls); voice shares the recent one kept here
        let own =
            req["conversation"].as_array().map(|c| crate::convo::conversation(c, kind == "claude"));
        if now_ms() - self.asked_ms > CONVERSATION_MS {
            self.history.clear();
        }
        let mut history = match own {
            Some(h) => h,
            None => {
                self.asked_ms = now_ms();
                std::mem::take(&mut self.history)
            }
        };
        let events = self.events.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut snap = Snapshot { events, home: home.clone() };
            // `"stream":true`: replies `{"delta"}` (a piece of the answer), `{"thinking"}` (of the reasoning) and
            // `{"tool":{name,input}}` before the final one
            let stream = req["stream"] == true;
            let (t2, r2) = (tx.clone(), req.clone());
            // whether a tool changed anything, for answers that say so
            let acted = std::rc::Rc::new(std::cell::Cell::new(false));
            let (acted_now, mut running) = (acted.clone(), String::new());
            let mut on_step = move |s: assist::Step| {
                match &s {
                    assist::Step::Tool(name, _) => running = name.to_string(),
                    assist::Step::ToolDone(_, false)
                        if !taunus_skills_api::honest::only_reads(&running) =>
                    {
                        acted_now.set(true)
                    }
                    _ => {}
                }
                if stream {
                    let v = match s {
                        assist::Step::Text(p) => json!({"delta": p}),
                        assist::Step::Thinking(p) => json!({"thinking": p}),
                        assist::Step::Tool(name, input) => {
                            json!({"tool": {"name": name, "input": input}})
                        }
                        assist::Step::ToolDone(text, error) => {
                            json!({"tool_result": {"text": text, "error": error}})
                        }
                    };
                    let _ = t2.send(Ev::Reply(cid, r2.clone(), v));
                }
            };
            let r = match (kind, claude, ollama, &home) {
                ("claude", Some(c), _, _) => assist::ask(&c.secret, &c.model, &q, &mut history, &mut snap, &mut on_step),
                ("ollama", _, Some(o), _) => ollama::ask(&o.url, &o.model, &q, &mut history, &mut snap, &mut on_step),
                ("homeassistant", _, _, Some((url, token))) => assist::ha_conversation(&agent(), url, token, &q, None).map(|(s, _)| s),
                _ => Err("No assistant account. Add Claude, Ollama or Home Assistant in Settings › Accounts.".into()),
            };
            // (Home Assistant acts by itself, without telling)
            let r = r.map(|answer| match kind {
                "claude" | "ollama" if !acted.get() && honest::claims_action(&answer) => {
                    eprintln!(
                        "taunus-accountsd: the answer claims an action no tool did: {answer:?}"
                    );
                    let instead = honest::nothing_done(&answer).to_string();
                    // nor does the model get to remember it as done
                    if let Some(last) = history.last_mut().filter(|m| m["role"] == "assistant") {
                        *last = json!({"role": "assistant", "content": instead});
                    }
                    instead
                }
                _ => answer,
            });
            let _ = tx.send(Ev::Answer(cid, req, r, history));
        });
    }

    /// The models of an Ollama account's server, for choosing one.
    pub fn ollama_models(&mut self, cid: u64, req: Value, id: u64) {
        let Some(url) = self
            .store
            .accounts
            .iter()
            .find(|a| a.id == id && a.kind == "ollama")
            .map(|a| a.url.clone())
        else {
            self.reply(cid, &req, json!({"error": "No such account."}));
            return;
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let v = match ollama::resolve(&url).and_then(|u| ollama::models(&u)) {
                Ok(m) => {
                    json!({"models": m.into_iter().map(|(name, tools)| json!({"name": name, "tools": tools})).collect::<Vec<_>>()})
                }
                Err(e) => json!({"error": e}),
            };
            let _ = tx.send(Ev::Reply(cid, req, v));
        });
    }

    pub fn set_model(&mut self, id: u64, model: &str) {
        if let Some(a) = self.store.get(id).filter(|a| a.kind == "ollama" && !model.is_empty()) {
            a.model = model.to_string();
            self.store.save();
            self.changed();
        }
    }
}

/// Debug builds: look for Ollama on the computer every 30 s (tdt-peer, the USB cable).
pub fn watch_ollama(tx: Sender<Ev>) {
    std::thread::spawn(move || loop {
        let found =
            ollama::detect().and_then(|url| ollama::check(&url).ok().map(|(_, m)| (url, m)));
        if tx.send(Ev::Ollama(found)).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_secs(30));
    });
}
