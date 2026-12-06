//! Voices for spoken answers: one Piper voice (VITS, ONNX; huggingface.co/rhasspy/piper-voices, licence per
//! voice in its MODEL_CARD) per language that has one. `<data>/models/piper/<code>.onnx` and `<code>.onnx.json`
//! (sample rate, espeak-ng voice, phoneme ids); downloaded with the language's speech model.
use crate::store::{fetch, Progress};
use std::path::{Path, PathBuf};

pub struct Voice {
    /// the speech model's code (catalog)
    pub code: &'static str,
    /// `<lang>/<locale>/<name>/<quality>/<locale>-<name>-<quality>` below the repository
    pub path: &'static str,
    pub mb: u32,
}

const fn v(code: &'static str, path: &'static str) -> Voice {
    Voice { code, path, mb: 63 }
}

pub const VOICES: &[Voice] = &[
    v("ar-tn", "ar/ar_JO/kareem/medium/ar_JO-kareem-medium"),
    v("ca", "ca/ca_ES/upc_ona/medium/ca_ES-upc_ona-medium"),
    v("cs", "cs/cs_CZ/jirka/medium/cs_CZ-jirka-medium"),
    v("de", "de/de_DE/thorsten/medium/de_DE-thorsten-medium"),
    v("en-in", "en/en_GB/alan/medium/en_GB-alan-medium"),
    v("en", "en/en_US/lessac/medium/en_US-lessac-medium"),
    v("es", "es/es_ES/davefx/medium/es_ES-davefx-medium"),
    v("fa", "fa/fa_IR/amir/medium/fa_IR-amir-medium"),
    v("fr", "fr/fr_FR/siwis/medium/fr_FR-siwis-medium"),
    v("hi", "hi/hi_IN/pratham/medium/hi_IN-pratham-medium"),
    v("it", "it/it_IT/paola/medium/it_IT-paola-medium"),
    v("ka", "ka/ka_GE/natia/medium/ka_GE-natia-medium"),
    v("nl", "nl/nl_NL/pim/medium/nl_NL-pim-medium"),
    v("pl", "pl/pl_PL/darkman/medium/pl_PL-darkman-medium"),
    v("pt", "pt/pt_BR/faber/medium/pt_BR-faber-medium"),
    v("ru", "ru/ru_RU/irina/medium/ru_RU-irina-medium"),
    v("sv", "sv/sv_SE/nst/medium/sv_SE-nst-medium"),
    v("te", "te/te_IN/maya/medium/te_IN-maya-medium"),
    v("tr", "tr/tr_TR/dfki/medium/tr_TR-dfki-medium"),
    v("uk", "uk/uk_UA/lada/medium/uk_UA-lada-medium"),
    v("vi", "vi/vi_VN/vais1000/medium/vi_VN-vais1000-medium"),
    v("zh", "zh/zh_CN/huayan/medium/zh_CN-huayan-medium"),
];

const BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main";

pub fn voice(code: &str) -> Option<&'static Voice> {
    VOICES.iter().find(|v| v.code == code)
}

pub fn voice_dir() -> PathBuf {
    taunus_core::paths::data_dir().join("models").join("piper")
}

/// The voice's model and its config, if both are on the device.
pub fn voice_files(dir: &Path, code: &str) -> Option<(PathBuf, PathBuf)> {
    let (m, c) = (dir.join(format!("{code}.onnx")), dir.join(format!("{code}.onnx.json")));
    (m.is_file() && c.is_file()).then_some((m, c))
}

/// settings.json `speak_answers` (default on): the assistant reads its answers out.
pub fn speak_answers(s: &taunus_core::settings::Settings) -> bool {
    s.get("speak_answers").and_then(|v| v.as_bool()).unwrap_or(true)
}

/// Downloads `v` (the config first: it is small); each file comes as `.part` and is renamed when complete.
pub fn download_voice(dir: &Path, v: &Voice, progress: Progress) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for ext in ["onnx.json", "onnx"] {
        let part = dir.join(format!("{}.{ext}.part", v.code));
        let r = fetch(&format!("{BASE}/{}.{ext}", v.path), &part, progress);
        if let Err(e) = r {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, dir.join(format!("{}.{ext}", v.code))).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn remove_voice(dir: &Path, code: &str) {
    for ext in ["onnx", "onnx.json"] {
        let _ = std::fs::remove_file(dir.join(format!("{code}.{ext}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voices_match_the_catalog() {
        for v in VOICES {
            assert!(crate::find(v.code).is_some(), "{} has no speech model", v.code);
            let name = v.path.rsplit('/').next().unwrap();
            assert!(v.path.contains(name.split('-').next().unwrap()), "{}", v.path);
        }
    }

    #[test]
    fn files_need_both() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("de.onnx"), b"x").unwrap();
        assert!(voice_files(t.path(), "de").is_none());
        std::fs::write(t.path().join("de.onnx.json"), b"{}").unwrap();
        assert!(voice_files(t.path(), "de").is_some());
        remove_voice(t.path(), "de");
        assert!(voice_files(t.path(), "de").is_none());
    }
}
