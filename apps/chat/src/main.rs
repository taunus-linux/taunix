//! taunus-chat: talk to a language model that runs on the device (see `llm`). One window (Slint, winit
//! backend) in the Taunus design; the `.slint` files only describe the look and talk to this file
//! through the `Chat` global.
//!
//! The conversation is kept in ~/.local/share/taunus/chat.json and comes back when Chat is opened again;
//! the unsent text of the input field is kept in the lifecycle state file (`taunus_core::lifecycle`), so
//! Chat can be ended in the background at any time.
taunus_i18n::load!();
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use taunus_theme::Look;

use taunus_llm as llm;
use taunus_llm::text;
use taunus_i18n::t;
mod online;
mod steps;
mod voice;

/// Questions go to Claude or Ollama (online.rs), not the model on the device.
static ONLINE: AtomicBool = AtomicBool::new(false);

slint::include_modules!();

pub const APP_ID: &str = "org.taunus.Chat";

/// What the UI thread keeps: the conversation (role, text) as the model sees it.
struct State {
    history: Vec<(String, String)>,
    messages: Rc<VecModel<Message>>,
    stop: Arc<AtomicBool>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// The model server, shared with the worker threads (one request at a time).
static SERVER: Mutex<Option<llm::Server>> = Mutex::new(None);

thread_local! {
    /// saves the window's state (set once the window exists)
    static STOP_UI: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

fn history_file() -> std::path::PathBuf {
    taunus_core::paths::data_dir().join("chat.json")
}

fn load_history() -> Vec<(String, String)> {
    std::fs::read(history_file())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<(String, String)>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|(r, _)| r == "user" || r == "assistant")
        .collect()
}

fn save_history(h: &[(String, String)]) {
    let _ = taunus_core::paths::write_atomic(&history_file(), serde_json::to_string(h).unwrap_or_default().as_bytes(), Some(0o600));
}

fn bubble(role: &str, text: &str) -> Message {
    Message { user: role == "user", steps: Default::default(), text: text::display(text).into(), pending: false, note: SharedString::new() }
}

fn save_state(ui: &ChatWindow) {
    let draft = ui.global::<Chat>().get_draft().to_string();
    taunus_core::lifecycle::save_state("chat", &serde_json::json!({ "draft": draft }));
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ended by the shell (in the background, or for the wake word): save and go
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| {
            with(|s| save_history(&s.history));
            STOP_UI.with(|f| f.borrow().as_ref().map(|f| f()));
            SERVER.lock().unwrap().take();
            taunus_core::lifecycle::exit();
        });
    });
    if std::env::args().any(|a| a == "--prefetch") {
        // started by the session (labwc autostart): lowest CPU and I/O priority, then read the model
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, 0, 19);
            // ioprio_set(IOPRIO_WHO_PROCESS, self, IOPRIO_CLASS_IDLE)
            libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
        }
        llm::prefetch();
        return Ok(());
    }
    let ui = ChatWindow::new()?;
    taunus_theme::follow_language();
    slint::set_xdg_app_id(APP_ID)?;
    taunus_theme::attach!(ui);
    let history = load_history();
    let messages = Rc::new(VecModel::from(history.iter().map(|(r, t)| bubble(r, t)).collect::<Vec<_>>()));
    let c = ui.global::<Chat>();
    c.set_messages(ModelRc::from(messages.clone()));
    c.set_developer(taunus_core::settings::Settings::load().developer());
    STATE.with(|s| *s.borrow_mut() = Some(State { history, messages, stop: Arc::new(AtomicBool::new(false)) }));

    let weak = ui.as_weak();
    c.on_send(move |text| {
        if let Some(ui) = weak.upgrade() {
            send(&ui, text.trim().to_string());
        }
    });
    c.on_stop(|| {
        with(|s| s.stop.store(true, Ordering::Relaxed));
    });
    let weak = ui.as_weak();
    c.on_clear(move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.global::<Chat>().get_busy() {
            return;
        }
        with(|s| {
            s.history.clear();
            s.messages.set_vec(Vec::new());
            save_history(&s.history);
        });
    });
    let weak = ui.as_weak();
    c.on_download(move || {
        if let Some(ui) = weak.upgrade() {
            download(&ui);
        }
    });

    let weak = ui.as_weak();
    c.on_retry(move || {
        if let Some(ui) = weak.upgrade() {
            start_model(&ui);
        }
    });

    // the input field as it was (the state file is written as it changes)
    if let Some(d) = taunus_core::lifecycle::load_state("chat").and_then(|v| v["draft"].as_str().map(String::from)) {
        c.set_draft(d.into());
    }
    let weak = ui.as_weak();
    STOP_UI.with(|f| *f.borrow_mut() = Some(Box::new(move || {
        if let Some(ui) = weak.upgrade() {
            save_state(&ui);
        }
    })));
    let saved = Rc::new(RefCell::new(c.get_draft()));
    let weak = ui.as_weak();
    let draft_timer = slint::Timer::default();
    draft_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(2), move || {
        let Some(ui) = weak.upgrade() else { return };
        let d = ui.global::<Chat>().get_draft();
        if *saved.borrow() != d {
            save_state(&ui);
            *saved.borrow_mut() = d;
        }
    });
    load_look(&ui);
    start_model(&ui);
    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-chat");
    ui.run()?;
    // the server goes with us (PR_SET_PDEATHSIG too, but be tidy)
    SERVER.lock().unwrap().take();
    Ok(())
}

fn load_look(ui: &ChatWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let look = Look::colours(taunus_wallpaper::current_seed());
        let _ = weak.upgrade_in_event_loop(move |ui| taunus_theme::apply!(ui.global::<Theme>(), &look));
    });
}

/// Model state shown in the UI: "missing" (offer the download), "loading", "ready", "error".
fn set_model_state(ui: &ChatWindow, state: &str, detail: &str) {
    let c = ui.global::<Chat>();
    c.set_model_state(state.into());
    c.set_model_detail(detail.into());
}

/// Claude or Ollama when set up and allowed, else the model on the device.
fn start_model(ui: &ChatWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let online = online::assistant();
        ONLINE.store(online.is_some(), Ordering::Relaxed);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Some(name) = online {
                ui.global::<Chat>().set_model_name(name.into());
                set_model_state(&ui, "ready", "");
            } else {
                start_local(&ui);
            }
        });
    });
}

fn start_local(ui: &ChatWindow) {
    let Some(model) = llm::installed() else {
        let m = &llm::MODELS[0];
        set_model_state(ui, "missing", &t!("chat.model-size", m.name, format!("{:.1}", m.size as f64 / 1e9)));
        return;
    };
    ui.global::<Chat>().set_model_name(model.name.into());
    set_model_state(ui, "loading", model.name);
    voice::report("loading");
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let r = llm::start_ready(model, "taunus-chat");
        let ok = r.is_ok();
        let err = r.as_ref().err().cloned().unwrap_or_default();
        if let Ok(s) = r {
            *SERVER.lock().unwrap() = Some(s);
        }
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if ok {
                set_model_state(&ui, "ready", "");
                // speech recognition makes room while the model is in memory
                voice::report("ready");
            } else {
                set_model_state(&ui, "error", &err);
            }
        });
    });
}

fn download(ui: &ChatWindow) {
    let c = ui.global::<Chat>();
    if c.get_model_state() == "downloading" {
        return;
    }
    let m = &llm::MODELS[0];
    set_model_state(ui, "downloading", m.name);
    c.set_progress(0.0);
    let stop = with(|s| {
        s.stop.store(false, Ordering::Relaxed);
        s.stop.clone()
    })
    .unwrap();
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let w = weak.clone();
        let r = llm::download(m, &stop, move |p| {
            let _ = w.upgrade_in_event_loop(move |ui| ui.global::<Chat>().set_progress(p));
        });
        let _ = weak.upgrade_in_event_loop(move |ui| match r {
            Ok(()) => start_local(&ui),
            Err(e) => set_model_state(&ui, "error", &t!("chat.download-failed", e)),
        });
    });
}

fn send(ui: &ChatWindow, text: String) {
    let c = ui.global::<Chat>();
    if text.is_empty() || c.get_busy() || c.get_model_state() != "ready" {
        return;
    }
    c.set_busy(true);
    let extra = llm::installed().map(|m| m.extra).unwrap_or("");
    let (convo, stop) = with(|s| {
        s.history.push(("user".into(), text.clone()));
        s.messages.push(bubble("user", &text));
        s.messages.push(Message { user: false, steps: Default::default(), text: SharedString::new(), pending: true, note: SharedString::new() });
        s.stop.store(false, Ordering::Relaxed);
        let mut convo = vec![("system".to_string(), llm::system_prompt())];
        convo.extend(trimmed(&s.history).iter().cloned());
        (convo, s.stop.clone())
    })
    .unwrap();

    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let answer = Arc::new(Mutex::new(String::new()));
        let work = Arc::new(Mutex::new(steps::Steps::default()));
        let a = answer.clone();
        // shows the answer so far and the steps taken
        let show = {
            let (a, work, w) = (answer.clone(), work.clone(), weak.clone());
            move || {
                let text = text::display(&a.lock().unwrap());
                let rows = work.lock().unwrap().rows();
                let _ = w.upgrade_in_event_loop(move |_| {
                    update_last(&text, true, "");
                    update_steps(rows);
                });
            }
        };
        let guard = SERVER.lock().unwrap();
        let r = match guard.as_ref() {
            _ if ONLINE.load(Ordering::Relaxed) => {
                let r = online::ask(&convo, &mut |ev| {
                    match ev {
                        online::Event::Text(piece) => {
                            work.lock().unwrap().settle();
                            a.lock().unwrap().push_str(piece);
                        }
                        online::Event::Thinking(piece) => work.lock().unwrap().thinking(piece),
                        online::Event::Tool(name, input) => work.lock().unwrap().tool(name, input),
                        online::Event::ToolDone(text, failed) => work.lock().unwrap().tool_done(text, failed),
                    }
                    show();
                });
                // the final answer is the one to keep (Claude's comes only there)
                r.map(|text| {
                    *a.lock().unwrap() = text;
                    None
                })
            }
            Some(server) => server.chat(
                &convo,
                extra,
                &stop,
                |piece| {
                    work.lock().unwrap().settle();
                    a.lock().unwrap().push_str(piece);
                    show();
                },
                |name, input, result| {
                    match result {
                        None => work.lock().unwrap().tool(name, input),
                        Some(r) => work.lock().unwrap().tool_done(r, r.starts_with("error")),
                    }
                    show();
                },
            ),
            None => Err(t!("chat.not-running")),
        };
        drop(guard);
        work.lock().unwrap().settle();
        let rows = work.lock().unwrap().rows();
        let answer = answer.lock().unwrap().trim().to_string();
        let stopped = stop.load(Ordering::Relaxed);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let note = match &r {
                Ok(Some(tps)) if ui.global::<Chat>().get_developer() => t!("chat.tokens-per-second", format!("{tps:.1}")),
                Err(e) => e.clone(),
                _ if stopped => t!("chat.stopped"),
                _ => String::new(),
            };
            update_last(&text::display(&answer), false, &note);
            update_steps(rows);
            with(|s| {
                if answer.is_empty() {
                    // keep the question, but the model saw no answer: let it try again next time
                    if r.is_err() {
                        s.history.pop();
                    }
                } else {
                    s.history.push(("assistant".into(), answer));
                }
                save_history(&s.history);
            });
            ui.global::<Chat>().set_busy(false);
        });
    });
}

fn update_steps(rows: Vec<Step>) {
    with(|s| {
        let n = s.messages.row_count();
        if n > 0 {
            let mut m = s.messages.row_data(n - 1).unwrap();
            m.steps = ModelRc::new(VecModel::from(rows));
            s.messages.set_row_data(n - 1, m);
        }
    });
}

fn update_last(text: &str, pending: bool, note: &str) {
    with(|s| {
        let n = s.messages.row_count();
        if n > 0 {
            let mut m = s.messages.row_data(n - 1).unwrap();
            m.text = text.into();
            m.pending = pending && text.is_empty();
            m.note = note.into();
            s.messages.set_row_data(n - 1, m);
        }
    });
}

/// The newest messages that fit comfortably in the context (rough: 4 characters per token, room for
/// the answer). Always starts with a user message.
fn trimmed(h: &[(String, String)]) -> &[(String, String)] {
    let budget = (llm::CONTEXT - 700) * 4; // room for the system prompt and the answer
    let mut used = 0;
    let mut start = h.len();
    while start > 0 && used + h[start - 1].1.len() <= budget {
        used += h[start - 1].1.len();
        start -= 1;
    }
    while start < h.len() && h[start].0 != "user" {
        start += 1;
    }
    &h[start.min(h.len().saturating_sub(1))..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_keeps_the_newest_from_a_user_message() {
        let m = |r: &str, n: usize| (r.to_string(), "x".repeat(n));
        let h = vec![m("user", 3000), m("assistant", 3000), m("user", 10), m("assistant", 10), m("user", 10)];
        let t = trimmed(&h);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].0, "user");
        // one huge question still goes out (the server reports if it does not fit)
        let h = vec![m("user", 99999)];
        assert_eq!(trimmed(&h).len(), 1);
    }
}
