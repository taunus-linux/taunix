//! taunus-chat: talk to a language model that runs on the device (see `llm`). One window (Slint, winit
//! backend) in the Taunus design; the `.slint` files only describe the look and talk to this file
//! through the `Chat` global.
//!
//! The conversations are kept (`chats`) and the open one comes back when Chat is opened again;
//! the unsent text of the input field is kept in the lifecycle state file (`taunus_core::lifecycle`), so
//! Chat can be ended in the background at any time.
taunus_i18n::load!();
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use taunus_theme::Look;

use taunus_i18n::t;
use taunus_llm as llm;
use taunus_llm::text;
mod chats;
mod model;
mod online;
mod steps;
mod turns;
mod voice;

/// Questions go to Claude or Ollama (online.rs), not the model on the device.
static ONLINE: AtomicBool = AtomicBool::new(false);

slint::include_modules!();

pub const APP_ID: &str = "org.taunus.Chat";

/// What the UI thread keeps: the conversation (role, text) as the model sees it.
struct State {
    chats: chats::Chats,
    turns: Rc<VecModel<Turn>>,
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

fn save(s: &State) {
    s.chats.save(&taunus_core::paths::data_dir());
}

/// The list of chats and the open one's name.
fn show_list(ui: &ChatWindow, s: &State) {
    let c = ui.global::<Chat>();
    let titles: Vec<slint::SharedString> = s.chats.titles().into_iter().map(Into::into).collect();
    c.set_chats(ModelRc::new(VecModel::from(titles)));
    c.set_current(s.chats.current.map_or(-1, |i| i as i32));
    c.set_chat_title(chats::title(s.chats.history()).into());
}

/// Another chat (or a changed list): save it and show the open one.
fn switch(ui: &ChatWindow, change: impl FnOnce(&mut chats::Chats)) {
    if ui.global::<Chat>().get_busy() {
        return;
    }
    with(|s| {
        change(&mut s.chats);
        s.turns.set_vec(turns::from_history(s.chats.history()));
        save(s);
        show_list(ui, s);
    });
}

fn save_state(ui: &ChatWindow) {
    let draft = ui.global::<Chat>().get_draft().to_string();
    taunus_core::lifecycle::save_state("chat", &serde_json::json!({ "draft": draft }));
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ended by the shell (in the background, or for the wake word): save and go
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| {
            with(|s| save(s));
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
    let chats = chats::Chats::load(&taunus_core::paths::data_dir());
    let turns = Rc::new(VecModel::from(turns::from_history(chats.history())));
    let c = ui.global::<Chat>();
    c.set_turns(ModelRc::from(turns.clone()));
    c.set_developer(taunus_core::settings::Settings::load().developer());
    STATE.with(|s| {
        *s.borrow_mut() = Some(State { chats, turns, stop: Arc::new(AtomicBool::new(false)) })
    });
    with(|s| show_list(&ui, s));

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
        if let Some(ui) = weak.upgrade() {
            switch(&ui, |c| c.start_new());
        }
    });
    let weak = ui.as_weak();
    c.on_open(move |i| {
        if let Some(ui) = weak.upgrade() {
            switch(&ui, |c| c.open(i as usize));
        }
    });
    let weak = ui.as_weak();
    c.on_delete(move || {
        if let Some(ui) = weak.upgrade() {
            switch(&ui, |c| c.delete());
        }
    });
    let weak = ui.as_weak();
    c.on_download(move || {
        if let Some(ui) = weak.upgrade() {
            if let Some(stop) = with(|s| s.stop.clone()) {
                model::download(&ui, stop);
            }
        }
    });

    let weak = ui.as_weak();
    c.on_retry(move || {
        if let Some(ui) = weak.upgrade() {
            model::start(&ui);
        }
    });

    // the input field as it was (the state file is written as it changes)
    if let Some(d) = taunus_core::lifecycle::load_state("chat")
        .and_then(|v| v["draft"].as_str().map(String::from))
    {
        c.set_draft(d.into());
    }
    let weak = ui.as_weak();
    STOP_UI.with(|f| {
        *f.borrow_mut() = Some(Box::new(move || {
            if let Some(ui) = weak.upgrade() {
                save_state(&ui);
            }
        }))
    });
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
    model::start(&ui);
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
        let _ =
            weak.upgrade_in_event_loop(move |ui| taunus_theme::apply!(ui.global::<Theme>(), &look));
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
        s.chats.ask(text.clone());
        save(s);
        show_list(ui, s);
        s.turns.push(turns::asked(&text));
        s.stop.store(false, Ordering::Relaxed);
        let mut convo = vec![("system".to_string(), llm::system_prompt())];
        // earlier tool calls go along (the model on the device gets them too, see llm)
        convo.extend(trimmed(s.chats.history()).iter().cloned());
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
                    with(|s| turns::progress(&s.turns, &text, rows));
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
                        online::Event::ToolDone(text, failed) => {
                            work.lock().unwrap().tool_done(text, failed)
                        }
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
        work.lock().unwrap().finish();
        let rows = work.lock().unwrap().rows();
        let records = work.lock().unwrap().records();
        let answer = answer.lock().unwrap().trim().to_string();
        let stopped = stop.load(Ordering::Relaxed);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let note = match &r {
                Ok(Some(tps)) if ui.global::<Chat>().get_developer() => {
                    t!("chat.tokens-per-second", format!("{tps:.1}"))
                }
                Err(e) => e.clone(),
                _ if stopped => t!("chat.stopped"),
                _ => String::new(),
            };
            with(|s| {
                turns::finish(&s.turns, &text::display(&answer), rows, &note, r.is_err());
                // what the tools did is kept with the chat, answer or not
                let acted = !records.is_empty();
                records.into_iter().for_each(|t| s.chats.push("tool", t));
                if answer.is_empty() {
                    // keep the question, but the model saw no answer: let it try again next time
                    if r.is_err() && !acted {
                        s.chats.pop();
                    }
                } else {
                    s.chats.push("assistant", answer);
                }
                save(s);
                show_list(&ui, s);
            });
            ui.global::<Chat>().set_busy(false);
        });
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
        let h = vec![
            m("user", 3000),
            m("assistant", 3000),
            m("user", 10),
            m("assistant", 10),
            m("user", 10),
        ];
        let t = trimmed(&h);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].0, "user");
        // one huge question still goes out (the server reports if it does not fit)
        let h = vec![m("user", 99999)];
        assert_eq!(trimmed(&h).len(), 1);
    }
}
