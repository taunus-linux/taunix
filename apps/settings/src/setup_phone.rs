//! The phone that sets the device up (docs/COMPANION.md 1.5): who leads Setup, and "end Setup".
//! companiond writes what the phone asked in `taunus_core::setup_link`; this looks at it twice a
//! second. The passcode is not here: the phone types it into authd's window, and Setup only ends
//! once authd says there is one.
use crate::report::{report, save_setting, shell};
use crate::setup::{marked, Step};
use crate::{Backend, SettingsWindow};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::time::Duration;
use taunus_core::{authd, settings::Settings, setup_link};

thread_local! {
    static TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// Look for the phone's wishes while Setup runs.
pub fn watch(ui: &SettingsWindow, steps: Vec<Step>) {
    setup_link::clear();
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    b.on_setup_lead_here(move || {
        report("taking Setup back from the phone", setup_link::set_lead(false));
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_setup_on_phone(false);
        }
    });
    let (weak, ending) = (ui.as_weak(), std::cell::Cell::new(false));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(500), move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        let asked = setup_link::read();
        if asked.phone_leads != b.get_setup_on_phone() {
            b.set_setup_on_phone(asked.phone_leads);
            // the phone has the steps now: a passcode window of this screen's is not wanted any
            // more
            if asked.phone_leads {
                b.invoke_pc_cancel();
            }
        }
        if asked.finish && !ending.get() {
            ending.set(true);
            finish(&steps);
        }
    });
    TIMER.with(|t| *t.borrow_mut() = Some(timer));
}

/// The phone ends Setup: only with a passcode. Every step counts as seen, the home screen comes
/// up, Setup closes.
fn finish(steps: &[Step]) {
    if !authd::status().is_ok_and(|s| s.length().is_some()) {
        // not yet: the phone may ask again
        let waiting = setup_link::Remote { finish: false, ..setup_link::read() };
        report("answering the phone", setup_link::write_in(&setup_link::path(), waiting));
        return;
    }
    let mut seen = Settings::load().get("setup_seen").cloned();
    for s in steps {
        seen = Some(marked(seen.as_ref(), *s));
    }
    if let Some(seen) = seen {
        save_setting("setup_seen", seen);
    }
    shell("setup-ending");
    slint::Timer::single_shot(Duration::from_millis(700), || {
        let _ = slint::quit_event_loop();
    });
}
