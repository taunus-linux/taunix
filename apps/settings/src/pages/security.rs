//! Security: the device passcode. Settings only shows what is set and asks taunus-authd to open the
//! passcode window (taunus-pinpad); the passcode is set, changed and removed there and nowhere
//! else.
use crate::report::{report, save_setting};
use crate::{Backend, LockApp, SettingsWindow};
use slint::ComponentHandle;
use std::cell::Cell;
use taunus_core::authd::{self, Status};
use taunus_core::settings::{Settings, APP_LOCK_APPS};
use taunus_i18n::t;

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

/// Backend properties: whether a passcode is set, the app lock rows.
fn render(ui: &SettingsWindow, status: Option<&str>) {
    let b = ui.global::<Backend>();
    b.set_pc_enabled(matches!(known(), Some(Status::Set { .. })));
    render_apps(ui);
    if let Some(s) = status {
        b.set_pc_status(s.into());
    }
}

/// App lock rows (the shell does the asking).
fn render_apps(ui: &SettingsWindow) {
    let on = Settings::load().app_lock();
    let rows: Vec<LockApp> = APP_LOCK_APPS
        .iter()
        .map(|(id, name)| LockApp {
            id: (*id).into(),
            name: app_name(name).into(),
            on: on.iter().any(|o| o == id),
        })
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

/// Back to the idle page (state on disk may have changed).
/// In Setup without a passcode, the step opens the passcode window by itself.
pub fn refresh(ui: &SettingsWindow) {
    reload();
    render(ui, None);
    let b = ui.global::<Backend>();
    // not while the phone has the steps: it asks for the window itself
    if b.get_setup() && !b.get_setup_on_phone() && matches!(known(), Some(Status::None)) {
        b.invoke_pc_start("on".into());
    }
}

thread_local! {
    /// looks at the passcode window until it has closed
    static WATCH: slint::Timer = slint::Timer::default();
}

/// While the window is open, ask now and then; when it has closed, read what is set.
fn watch(ui: &SettingsWindow) {
    let weak = ui.as_weak();
    WATCH.with(|t| {
        t.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(500), move || {
            if matches!(authd::passcode_window().as_deref(), Ok("open")) {
                return;
            }
            WATCH.with(|t| t.stop());
            if let Some(ui) = weak.upgrade() {
                reload();
                render(&ui, Some(""));
            }
        })
    });
}

pub fn connect(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    reload();
    render(ui, Some(""));

    let weak = ui.as_weak();
    b.on_set_app_lock(move |id, on| {
        let mut list = Settings::load().app_lock();
        list.retain(|x| x.as_str() != id.as_str());
        if on {
            list.push(id.to_string());
        }
        save_setting("app_lock", serde_json::Value::from(list));
        if let Some(ui) = weak.upgrade() {
            render_apps(&ui);
        }
    });

    // Setup moves on: the window is closed, nothing is changed
    b.on_pc_cancel(|| {
        report("closing the passcode window", authd::close_passcode_window());
    });
    // the passcode window is authd's: Settings asks for it and then waits for it to close
    let weak = ui.as_weak();
    b.on_pc_start(move |kind| {
        let Some(ui) = weak.upgrade() else { return };
        match authd::open_passcode_window(&kind).as_deref() {
            Ok("ok") | Ok("busy") => watch(&ui),
            r => {
                eprintln!("taunus-settings: passcode window: {r:?}");
                ui.global::<Backend>().set_pc_status(t!("security.could-not-save").into());
            }
        }
    });
}
