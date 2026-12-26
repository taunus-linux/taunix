//! Casting › Quick Share: whether phones see the device (taunus-quickshare). The shell asks about
//! what they send.
use crate::{worker, Backend, SettingsWindow};
use slint::ComponentHandle;
use taunus_i18n::{t, tn};
use taunus_quickshare::{Choice, State};

/// The segments, in order.
const CHOICES: [Choice; 3] = [Choice::Off, Choice::TenMinutes, Choice::Always];

fn show(ui: &SettingsWindow, state: Result<State, String>) {
    let b = ui.global::<Backend>();
    let (choice, note) = match state {
        Ok(State::Hidden) => (0, t!("casting.qs-hidden")),
        Ok(State::For(secs)) => (1, tn!("casting.qs-minutes", secs.div_ceil(60) as usize)),
        Ok(State::Always) => (2, t!("casting.qs-always-note")),
        Err(e) => {
            eprintln!("taunus-settings: quick share: {e}");
            (0, t!("casting.qs-missing"))
        }
    };
    b.set_qs_choice(choice);
    b.set_qs_note(note.into());
}

/// Run `change`, then show how things are.
fn after(ui: &SettingsWindow, change: impl FnOnce() -> Result<(), String> + Send + 'static) {
    let weak = ui.as_weak();
    worker::spawn(move || {
        let state = change().and_then(|()| taunus_quickshare::state().map_err(|e| e.to_string()));
        let _ = weak.upgrade_in_event_loop(move |ui| show(&ui, state));
    });
}

pub fn refresh(ui: &SettingsWindow) {
    after(ui, || Ok(()));
}

pub fn connect(ui: &SettingsWindow) {
    let weak = ui.as_weak();
    ui.global::<Backend>().on_set_quickshare(move |i| {
        let (Some(ui), Some(&choice)) = (weak.upgrade(), CHOICES.get(i as usize)) else { return };
        after(&ui, move || taunus_quickshare::set(choice));
    });
    refresh(ui);
}
