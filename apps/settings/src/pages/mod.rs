//! One module per page: each connects its part of the `Backend` global to the system.
use crate::Backend;
use crate::SettingsWindow;
use slint::ComponentHandle;

mod about;
mod accounts;
mod accounts_actions;
mod accounts_ollama;
mod accounts_service;
mod accounts_web;
mod casting;
mod developer;
mod display;
mod keyboard;
mod language;
mod location;
mod network;
mod phones;
mod power;
mod quickshare;
mod refresh;
mod security;
mod sound;
mod speech;
mod sysinfo;
mod update;
pub mod wallpaper;

pub use accounts_actions::open as open_accounts;

pub fn connect(ui: &SettingsWindow) {
    display::connect(ui);
    sound::connect(ui);
    casting::connect(ui);
    phones::connect(ui);
    quickshare::connect(ui);
    keyboard::connect(ui);
    language::connect(ui);
    speech::connect(ui);
    power::connect(ui);
    security::connect(ui);
    about::connect(ui);
    update::connect(ui);
    developer::connect(ui);
    accounts::connect(ui);
    let loc = location::connect(ui);
    let net = network::connect(ui);

    // opening a page refreshes what other programs may have changed since
    let weak = ui.as_weak();
    ui.global::<Backend>().on_page_opened(move |page| {
        network::opened(&net, page);
        let Some(ui) = weak.upgrade() else { return };
        match page {
            2 => display::refresh(&ui),
            3 => sound::refresh(&ui),
            4 => language::refresh(&ui),
            5 => security::refresh(&ui),
            7 => {
                about::refresh(&ui);
                update::refresh(&ui);
            }
            8 => developer::refresh(&ui),
            9 => accounts::opened(&ui),
            10 => {
                casting::refresh(&ui);
                quickshare::refresh(&ui);
            }
            11 => location::opened(&ui, &loc),
            12 => ui.global::<Backend>().invoke_speech_open(),
            13 => phones::refresh(&ui),
            _ => {}
        }
    });
}
