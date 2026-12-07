//! Security: the device passcode.
use super::passcode_flow::{Flow, Kind, Outcome};
use crate::{Backend, LockApp, SettingsWindow};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use taunus_i18n::t;
use std::rc::Rc;
use taunus_core::authd::{self, Status};
use taunus_core::passcode;
use taunus_core::settings::{Settings, APP_LOCK_APPS};

type Shared = Rc<RefCell<Option<Flow>>>;

thread_local! {
    /// what taunus-authd (the only holder of the passcode) last said
    static KNOWN: Cell<Option<Status>> = const { Cell::new(None) };
}

/// Ask the service again.
fn reload() {
    let st = authd::status().map_err(|e| eprintln!("taunus-settings: passcode status: {e}")).ok();
    KNOWN.with(|k| k.set(st));
}

fn known() -> Option<Status> {
    KNOWN.with(Cell::get)
}

fn current_length() -> Option<usize> {
    known().and_then(|s| s.length()).filter(|n| *n > 0)
}

/// Backend properties from the flow (or the idle page when there is none).
fn render(ui: &SettingsWindow, flow: &Option<Flow>, status: Option<&str>) {
    let b = ui.global::<Backend>();
    b.set_pc_enabled(matches!(known(), Some(Status::Set { .. })));
    render_apps(ui);
    if let Some(s) = status {
        b.set_pc_status(s.into());
    }
    match flow {
        None => b.set_pc_step("".into()),
        Some(f) => {
            let len = f.auto_length(current_length());
            b.set_pc_step(format!("{:?}", f.step).to_lowercase().into());
            b.set_pc_title(f.title().into());
            b.set_pc_prompt(f.prompt().into());
            b.set_pc_message(f.message.as_str().into());
            b.set_pc_length(len.unwrap_or(0) as i32);
            b.set_pc_filled(f.entry.len() as i32);
        }
    }
}

/// App lock rows (the shell does the asking).
fn render_apps(ui: &SettingsWindow) {
    let on = Settings::load().app_lock();
    let rows: Vec<LockApp> = APP_LOCK_APPS
        .iter()
        .map(|(id, name)| LockApp { id: (*id).into(), name: app_name(name).into(), on: on.iter().any(|o| o == id) })
        .collect();
    ui.global::<Backend>().set_lock_apps(std::rc::Rc::new(slint::VecModel::from(rows)).into());
}

/// The name of a built-in app-lock entry (APP_LOCK_APPS keeps English names).
fn app_name(name: &str) -> String {
    match name {
        "Browser" => t!("security.browser"),
        other => other.to_string(),
    }
}

/// Store a new passcode (None = remove it) in the auth service, the only place it is kept.
fn save(old: Option<&str>, new: Option<&str>) -> Result<(), String> {
    let r = authd::set_passcode(old, new);
    reload();
    match r.as_deref() {
        Ok("ok") => {
            // older systems kept a copy in the user's config dir: it is not used any more
            let _ = passcode::set(None);
            // the shell tells a phone that asked for this (flow.open passcode)
            taunus_core::control::send("passcode-changed");
            Ok(())
        }
        Ok("wrong") => Err(t!("security.not-saved")),
        Ok(w) if w.starts_with("wait ") => Err(wait_message(w)),
        _ => {
            eprintln!("taunus-settings: passcode: {r:?}");
            Err(t!("security.could-not-save"))
        }
    }
}

fn wait_message(answer: &str) -> String {
    let secs: u64 = answer.trim_start_matches("wait ").trim().parse().unwrap_or(30);
    t!("security.too-many", secs.max(1))
}

/// A code is complete: advance the flow, store the result when it is finished.
fn complete(ui: &SettingsWindow, flow: &Shared, code: String) {
    let mut slot = flow.borrow_mut();
    let Some(f) = slot.as_mut() else { return };
    // the current code is checked by the service (it counts wrong ones)
    let wait = RefCell::new(None);
    let check = |c: &str| match authd::check(c) {
        Ok(a) if a == "ok" => true,
        Ok(a) if a.starts_with("wait ") => {
            *wait.borrow_mut() = Some(wait_message(&a));
            false
        }
        _ => false,
    };
    let out = f.accept(&code, check);
    if let Some(m) = wait.into_inner() {
        f.message = m;
    }
    match out {
        Outcome::Next => render(ui, &slot, None),
        Outcome::Finished(new, msg) => {
            let msg = match save(f.current(), new.as_deref()) {
                // the English messages come from passcode_flow.rs (its tests compare them)
                Ok(()) => match msg {
                    "Passcode set" => t!("passcode.set"),
                    "Passcode removed" => t!("passcode.removed"),
                    other => other.to_string(),
                },
                Err(m) => m,
            };
            *slot = None;
            render(ui, &slot, Some(&msg));
        }
    }
}

/// Back to the idle page (state on disk may have changed).
/// In Setup without a passcode, the step opens straight on the keypad.
pub fn refresh(ui: &SettingsWindow) {
    reload();
    render(ui, &None, None);
    let b = ui.global::<Backend>();
    if b.get_setup() && matches!(known(), Some(Status::None)) {
        b.invoke_pc_start("on".into());
    }
}

pub fn connect(ui: &SettingsWindow) {
    let flow: Shared = Rc::default();
    let b = ui.global::<Backend>();
    reload();
    render(ui, &None, Some(""));

    let weak = ui.as_weak();
    b.on_set_app_lock(move |id, on| {
        let mut list = Settings::load().app_lock();
        list.retain(|x| x.as_str() != id.as_str());
        if on {
            list.push(id.to_string());
        }
        let _ = Settings::save([("app_lock".to_string(), serde_json::Value::from(list))]);
        if let Some(ui) = weak.upgrade() {
            render_apps(&ui);
        }
    });

    let (weak, fl) = (ui.as_weak(), flow.clone());
    b.on_pc_start(move |kind| {
        let kind = match kind.as_str() {
            "on" => Kind::On,
            "off" => Kind::Off,
            _ => Kind::Change,
        };
        *fl.borrow_mut() = Some(Flow::start(kind));
        if let Some(ui) = weak.upgrade() {
            render(&ui, &fl.borrow(), Some(""));
        }
    });
    let (weak, fl) = (ui.as_weak(), flow.clone());
    b.on_pc_digit(move |d| {
        let done = fl.borrow_mut().as_mut().and_then(|f| f.digit(&d, current_length()));
        let Some(ui) = weak.upgrade() else { return };
        match done {
            Some(code) => complete(&ui, &fl, code),
            None => render(&ui, &fl.borrow(), None),
        }
    });
    let (weak, fl) = (ui.as_weak(), flow.clone());
    b.on_pc_back(move || {
        if let Some(f) = fl.borrow_mut().as_mut() {
            f.back();
        }
        if let Some(ui) = weak.upgrade() {
            render(&ui, &fl.borrow(), None);
        }
    });
    let (weak, fl) = (ui.as_weak(), flow.clone());
    b.on_pc_submit(move || {
        let code = fl.borrow_mut().as_mut().and_then(|f| f.submit());
        if let (Some(code), Some(ui)) = (code, weak.upgrade()) {
            complete(&ui, &fl, code);
        }
    });
    let (weak, fl) = (ui.as_weak(), flow);
    b.on_pc_cancel(move || {
        *fl.borrow_mut() = None;
        if let Some(ui) = weak.upgrade() {
            render(&ui, &None, Some(""));
        }
    });
}
