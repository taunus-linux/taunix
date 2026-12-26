//! Language: the system-wide `language` setting; every program follows it by itself (taunus-i18n).
use crate::report::save_setting;
use crate::{worker, Backend, SettingsWindow};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use taunus_core::settings::Settings;
use taunus_i18n::LANGUAGES;

type Language = (&'static str, &'static str);

/// The languages to offer, and which one is chosen. The template only for developers (or while it
/// is chosen).
fn choices(developer: bool, chosen: &str) -> (Vec<Language>, usize) {
    let offered: Vec<Language> = LANGUAGES
        .iter()
        .copied()
        .filter(|&(c, _)| c != "template" || developer || chosen == c)
        .collect();
    let find = |code: &str| offered.iter().position(|&(c, _)| c == code);
    let at = find(chosen).or_else(|| find(taunus_i18n::DEFAULT)).unwrap_or(0);
    (offered, at)
}

fn available() -> (Vec<Language>, usize) {
    choices(Settings::load().developer(), &taunus_i18n::current())
}

pub fn refresh(ui: &SettingsWindow) {
    let (offered, at) = available();
    let b = ui.global::<Backend>();
    let names: Vec<SharedString> = offered.iter().map(|&(_, name)| name.into()).collect();
    b.set_language_names(ModelRc::new(VecModel::from(names)));
    b.set_language(at as i32);
}

pub fn connect(ui: &SettingsWindow) {
    refresh(ui);
    ui.global::<Backend>().on_set_language(|i| {
        let Some(&(code, _)) = available().0.get(i as usize) else { return };
        worker::spawn(move || {
            save_setting("language", code);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_is_for_developers() {
        let pick = |developer, chosen| {
            let (offered, at) = choices(developer, chosen);
            (offered.iter().map(|&(c, _)| c).collect::<Vec<_>>(), at)
        };
        assert_eq!(pick(false, "en"), (vec!["en", "de"], 0));
        assert_eq!(pick(false, "de"), (vec!["en", "de"], 1));
        assert_eq!(pick(true, "en"), (vec!["en", "de", "template"], 0));
        assert_eq!(pick(false, "template"), (vec!["en", "de", "template"], 2));
        assert_eq!(pick(false, "xx"), (vec!["en", "de"], 0));
    }
}
