//! Vosk's small models (alphacephei.com/vosk/models; Apache-2.0): mostly ~40-60 MB (a few up to
//! 300), fast enough for the device.

pub struct Model {
    /// what settings.json and the socket call it
    pub code: &'static str,
    /// in the language itself
    pub name: &'static str,
    /// the archive's (and its folder's) name: `https://alphacephei.com/vosk/models/<file>.zip`
    pub file: &'static str,
    pub mb: u32,
}

const fn m(code: &'static str, name: &'static str, file: &'static str, mb: u32) -> Model {
    Model { code, name, file, mb }
}

pub const MODELS: &[Model] = &[
    m("ar-tn", "العربية (تونس)", "vosk-model-small-ar-tn-0.1-linto", 165),
    m("ca", "Català", "vosk-model-small-ca-0.4", 43),
    m("cs", "Čeština", "vosk-model-small-cs-0.4-rhasspy", 46),
    m("de", "Deutsch", "vosk-model-small-de-0.15", 46),
    m("en-in", "English (India)", "vosk-model-small-en-in-0.4", 36),
    m("en", "English (US)", "vosk-model-small-en-us-0.15", 41),
    m("eo", "Esperanto", "vosk-model-small-eo-0.42", 43),
    m("es", "Español", "vosk-model-small-es-0.42", 39),
    m("fa", "فارسی", "vosk-model-small-fa-0.5", 62),
    m("fr", "Français", "vosk-model-small-fr-0.22", 42),
    m("gu", "ગુજરાતી", "vosk-model-small-gu-0.42", 108),
    m("hi", "हिन्दी", "vosk-model-small-hi-0.22", 44),
    m("it", "Italiano", "vosk-model-small-it-0.22", 49),
    m("ja", "日本語", "vosk-model-small-ja-0.22", 49),
    m("ka", "ქართული", "vosk-model-small-ka-0.42", 45),
    m("kk", "Қазақ тілі", "vosk-model-small-kz-0.42", 59),
    m("ko", "한국어", "vosk-model-small-ko-0.22", 86),
    m("ky", "Кыргызча", "vosk-model-small-ky-0.42", 51),
    m("nl", "Nederlands", "vosk-model-small-nl-0.22", 40),
    m("pl", "Polski", "vosk-model-small-pl-0.22", 52),
    m("pt", "Português", "vosk-model-small-pt-0.3", 32),
    m("ru", "Русский", "vosk-model-small-ru-0.22", 46),
    m("sv", "Svenska", "vosk-model-small-sv-rhasspy-0.15", 303),
    m("te", "తెలుగు", "vosk-model-small-te-0.42", 60),
    m("tg", "Тоҷикӣ", "vosk-model-small-tg-0.22", 51),
    m("tr", "Türkçe", "vosk-model-small-tr-0.3", 36),
    m("uk", "Українська", "vosk-model-small-uk-v3-small", 143),
    m("uz", "Oʻzbekcha", "vosk-model-small-uz-0.22", 51),
    m("vi", "Tiếng Việt", "vosk-model-small-vn-0.4", 33),
    m("zh", "中文", "vosk-model-small-cn-0.22", 43),
];

/// The model of a language code, None for one there is no model for.
pub fn find(code: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.code == code)
}

impl Model {
    /// Where the archive is downloaded from.
    pub fn url(&self) -> String {
        format!("https://alphacephei.com/vosk/models/{}.zip", self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_sane() {
        let mut codes: Vec<_> = MODELS.iter().map(|m| m.code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), MODELS.len());
        assert!(MODELS.iter().all(|m| m.file.starts_with("vosk-model-small-")));
    }
}
