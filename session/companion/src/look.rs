//! What the device looks like, for the phone to look the same: name, form, language, wallpaper,
//! font.
use taunus_companion_ipc::Info;
use taunus_core::form::FormFactor;
use taunus_core::settings::Settings;

pub fn info() -> Info {
    let seed = taunus_wallpaper::current_seed();
    Info {
        name: taunus_device::get().map_or_else(|_| "Taunus".into(), |p| p.name.clone()),
        form: match taunus_core::form::form_factor() {
            FormFactor::Tv => "tv".into(),
            FormFactor::Tab => "tab".into(),
        },
        lang: taunus_i18n::current(),
        seed,
        hue: Some(taunus_wallpaper::hue_of(seed)),
        font: Settings::load().font().into(),
    }
}
