//! Keyboard: show/hide the on-screen keyboard (the try-it field is a plain text field).
use crate::report::shell;
use crate::{worker, Backend, SettingsWindow};
use slint::ComponentHandle;

pub fn connect(ui: &SettingsWindow) {
    ui.global::<Backend>().on_toggle_keyboard(|| {
        worker::spawn(|| {
            shell("keyboard toggle");
        })
    });
}
