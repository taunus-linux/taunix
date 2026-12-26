//! Casting: what may play here. Only the settings are written; taunus-castd follows them.
use crate::report::save_setting;
use crate::{worker, Backend, SettingsWindow};
use slint::ComponentHandle;
use std::path::Path;
use taunus_core::settings::Settings;

pub fn refresh(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let s = Settings::load();
    b.set_cast_bluetooth(s.cast_bluetooth());
    b.set_cast_airplay(s.airplay_speaker());
    b.set_cast_spotify(s.spotify_speaker());
}

pub fn connect(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    b.set_cast_airplay_available(Path::new("/usr/bin/shairport-sync").exists());
    b.set_cast_spotify_available(
        taunus_core::DEBUG_BUILD && Path::new("/usr/bin/spotifyd").exists(),
    );
    refresh(ui);
    b.on_set_cast(|key, on| {
        let key = key.to_string();
        worker::spawn(move || {
            save_setting(key, on);
        });
    });
}
