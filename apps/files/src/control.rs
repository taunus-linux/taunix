//! The window's callbacks: moving about, selecting, and the chooser's answer.
//! Changes to files are in `actions`.
use crate::actions::{self, Pending};
use crate::browse::{Browser, Tap, PAGE};
use crate::jobs::Job;
use crate::view::render;
use crate::{Ask, Files, FilesWindow};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use taunus_app::{ComponentHandle, Timer, TimerMode};
use taunus_fs::chooser::Mode;

pub struct Control {
    pub browser: Browser,
    pub pending: Pending,
    pub job: Option<Job>,
    /// the chooser's answer, once given
    pub answer: Option<Vec<PathBuf>>,
    /// looks for changes made by other programs; stops when dropped
    watch: Timer,
    /// the picture viewer and the music bar
    pub show: crate::show::Shared,
}

const WATCH_EVERY: Duration = Duration::from_secs(1);

pub type Shared = Rc<RefCell<Control>>;

/// Print the answer and end. Replaced in tests.
fn finish(c: &mut Control, paths: Vec<PathBuf>) {
    if !cfg!(test) {
        if !paths.is_empty() {
            println!("{}", taunus_fs::chooser::answer(&paths));
        }
        let _ = taunus_app::quit_event_loop();
    }
    c.answer = Some(paths);
}

fn tap(ui: &FilesWindow, c: &mut Control, row: usize) {
    match c.browser.tap(row) {
        Ok(Tap::Chosen(p)) => finish(c, vec![p]),
        Ok(Tap::Name(n)) => ui.global::<Files>().set_name(n.into()),
        Ok(Tap::Changed) => render(ui, &c.browser),
        Ok(Tap::Nothing) => {}
        Ok(Tap::Show(kind, list)) => c.show.borrow_mut().open(ui, kind, list),
        Err(e) => actions::show_error(ui, c, &e),
    }
}

/// The chooser's main button.
fn accept(ui: &FilesWindow, c: &mut Control) {
    match c.browser.mode() {
        Some(Mode::Folder) => {
            let dir = c.browser.dir.clone();
            finish(c, vec![dir]);
        }
        Some(Mode::OpenMany) if !c.browser.selected.is_empty() => {
            let all = c.browser.selected.iter().cloned().collect();
            finish(c, all);
        }
        Some(Mode::Save) => actions::save_as(ui, c, |c, p| finish(c, vec![p])),
        _ => {}
    }
}

/// Back: false lets the window close.
fn back(ui: &FilesWindow, c: &mut Control) -> bool {
    if c.show.borrow_mut().back(ui) {
        return true;
    }
    if c.browser.selecting {
        c.browser.toggle_selecting();
    } else if c.browser.can_up() {
        if let Err(e) = c.browser.up() {
            actions::show_error(ui, c, &e);
        }
    } else if c.browser.request.is_some() {
        finish(c, Vec::new());
        return true;
    } else {
        return false;
    }
    render(ui, &c.browser);
    true
}

pub fn wire(ui: &FilesWindow, browser: Browser) -> Shared {
    let name = browser.request.as_ref().and_then(|r| r.name.clone()).unwrap_or_default();
    let shared: Shared = Rc::new(RefCell::new(Control {
        browser,
        pending: Pending::None,
        job: None,
        answer: None,
        watch: Timer::default(),
        show: Default::default(),
    }));
    let f = ui.global::<Files>();
    f.set_name(name.into());
    f.set_ask(Ask::None);
    render(ui, &shared.borrow().browser);

    // every callback: the window and the state, then the window is drawn from the state
    macro_rules! on {
        ($set:ident, |$ui:ident, $c:ident $(, $arg:ident)*| $body:block) => {{
            let (weak, shared) = (ui.as_weak(), shared.clone());
            f.$set(move |$($arg),*| {
                let $ui = weak.unwrap();
                let $c = &mut *shared.borrow_mut();
                $body
            });
        }};
    }
    on!(on_open, |ui, c, row| { tap(&ui, c, row as usize) });
    on!(on_hold, |ui, c, row| {
        c.browser.hold(row as usize);
        render(&ui, &c.browser);
    });
    on!(on_up, |ui, c| {
        if let Err(e) = c.browser.up() {
            actions::show_error(&ui, c, &e);
        }
        render(&ui, &c.browser);
    });
    on!(on_back, |ui, c| { back(&ui, c) });
    on!(on_show_more, |ui, c| {
        c.browser.shown += PAGE;
        render(&ui, &c.browser);
    });
    on!(on_toggle_select, |ui, c| {
        c.browser.toggle_selecting();
        render(&ui, &c.browser);
    });
    on!(on_select_all, |ui, c| {
        c.browser.select_all();
        render(&ui, &c.browser);
    });
    on!(on_copy, |ui, c| {
        c.browser.take(false);
        render(&ui, &c.browser);
    });
    on!(on_move, |ui, c| {
        c.browser.take(true);
        render(&ui, &c.browser);
    });
    on!(on_drop_paste, |ui, c| {
        c.browser.clipboard = None;
        render(&ui, &c.browser);
    });
    on!(on_accept, |ui, c| { accept(&ui, c) });
    on!(on_cancel, |_ui, c| { finish(c, Vec::new()) });
    on!(on_new_folder, |ui, c| { actions::ask_new_folder(&ui, c) });
    on!(on_rename, |ui, c| { actions::ask_rename(&ui, c) });
    on!(on_delete, |ui, c| { actions::ask_delete(&ui, c) });
    on!(on_paste, |ui, c| { actions::paste(&ui, c) });
    on!(on_confirm, |ui, c| { actions::confirm(&ui, c) });
    on!(on_clash, |ui, c, choice| { actions::resolve(&ui, c, choice) });
    on!(on_dismiss, |ui, c| { actions::dismiss(&ui, c) });
    on!(on_job_done, |ui, c| { actions::job_done(&ui, c) });
    on!(on_goto, |ui, c, folder| {
        c.show.borrow_mut().back(&ui);
        match c.browser.go(std::path::Path::new(folder.as_str())) {
            Ok(()) => render(&ui, &c.browser),
            Err(e) => actions::show_error(&ui, c, &e),
        }
    });
    crate::show::wire(ui, &shared);

    // weak: the timer lives in the state it reads
    let (weak, state) = (ui.as_weak(), Rc::downgrade(&shared));
    shared.borrow().watch.start(TimerMode::Repeated, WATCH_EVERY, move || {
        let (Some(ui), Some(state)) = (weak.upgrade(), state.upgrade()) else { return };
        let Ok(mut c) = state.try_borrow_mut() else { return };
        // a running copy changes the folder all the time and renders when it ends
        if c.job.is_none() && c.browser.changed() {
            render(&ui, &c.browser);
        }
    });
    shared
}
