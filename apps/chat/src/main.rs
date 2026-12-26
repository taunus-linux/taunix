//! taunus-chat: talk to a language model that runs on the device (see `llm`). One window (Slint,
//! winit backend) in the Taunus design; the `.slint` files only describe the look and talk to this
//! file through the `Chat` global.
//!
//! The conversations are kept (`chats`) and the open one comes back when Chat is opened again;
//! the unsent text of the input field is kept in the lifecycle state file
//! (`taunus_core::lifecycle`), so Chat can be ended in the background at any time.
taunus_i18n::load!();
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use taunus_theme::Look;

use taunus_llm as llm;
mod ask;
mod chats;
mod model;
mod online;
mod steps;
mod turns;
mod voice;
mod words;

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
    /// saves the window's state (set once the window exists)
    static SAVE_UI: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// The model server, shared with the worker threads (one request at a time).
static SERVER: Mutex<Option<llm::Server>> = Mutex::new(None);

fn save(s: &State) {
    if let Err(e) = s.chats.save(&taunus_core::paths::data_dir()) {
        eprintln!("taunus-chat: cannot save the chats: {e}");
    }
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
            SAVE_UI.with(|f| f.borrow().as_ref().map(|f| f()));
            end_server();
            taunus_core::lifecycle::exit();
        });
    });
    if std::env::args().any(|a| a == "--prefetch") {
        // started by the session (labwc autostart): lowest CPU and I/O priority, then read
        // the model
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
            ask::send(&ui, text.trim().to_string());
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
    SAVE_UI.with(|f| {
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
    end_server();
    Ok(())
}

/// Ends the model server, unless it is answering: the window must not wait for that, and the
/// server goes with us anyway (PR_SET_PDEATHSIG).
fn end_server() {
    if let Ok(mut server) = SERVER.try_lock() {
        server.take();
    }
}

fn load_look(ui: &ChatWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let look = Look::colours(taunus_wallpaper::current_seed());
        let _ =
            weak.upgrade_in_event_loop(move |ui| taunus_theme::apply!(ui.global::<Theme>(), &look));
    });
}
