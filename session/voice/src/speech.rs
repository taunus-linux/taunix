//! Speech recognition languages on the device (taunus-speech): which are there and in use, download
//! and remove. Downloads run here, not in Settings, so they go on when it closes. A model that
//! arrives is in use at once if fewer than two are. A language's voice for spoken answers
//! (taunus-speech `voices`) comes with its model and goes with it; languages already on the device
//! get theirs at start.
//!
//! Socket: `{"speech":"list"}` → that client gets `{"speech":{"max":2,"models":[{code, name, mb,
//! installed, active, percent (-1: not downloading), error}]}}`, every client again whenever it
//! changes. `{"speech_download":code}`, `{"speech_cancel":code}`, `{"speech_remove":code}`,
//! `{"speech_active":code,"on":bool}` (settings.json `speech_languages`), `{"speak_answers":bool}`
//! (settings.json `speak_answers`; on: the voices of the languages in use come). The state has
//! `"speak":bool` too.
use crate::Ev;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use taunus_core::settings::Settings;
use taunus_speech as sp;

/// What a download thread reports.
pub enum Dl {
    Progress(&'static str, u8),
    Done(&'static str, Result<(), String>),
}

#[derive(Default)]
pub struct Models {
    /// running downloads: percent, and the flag that stops them
    running: HashMap<&'static str, (u8, Arc<AtomicBool>)>,
    errors: HashMap<&'static str, String>,
}

impl Models {
    /// Nothing on the device yet: the device language's model comes (else English), as whisper's
    /// did before.
    pub fn start(&mut self, tx: &Sender<Ev>) {
        // whisper's model is not used any more
        let _ = std::fs::remove_file(
            taunus_core::paths::data_dir().join("models/ggml-base.en-q5_1.bin"),
        );
        if sp::installed(&sp::dir()).is_empty() {
            let lang = taunus_i18n::current();
            let code = sp::find(&lang).map_or("en", |m| m.code);
            self.download(code, tx);
        }
        // models from before spoken answers: their voices
        if sp::speak_answers(&Settings::load()) {
            self.voices(tx);
        }
    }

    /// The voices of the languages in use that are not on the device.
    fn voices(&mut self, tx: &Sender<Ev>) {
        for (c, _) in sp::in_use() {
            if needs_voice(c) {
                self.download(c, tx);
            }
        }
    }

    /// A socket request. Some(true): the state changed (send `state()`); Some(false): only asked
    /// for it. `reload`: the language in use may be another now.
    pub fn request(&mut self, v: &Value, tx: &Sender<Ev>, reload: &mut bool) -> Option<bool> {
        let code = |k: &str| v[k].as_str().and_then(sp::find).map(|m| m.code);
        if v["speech"] == "list" {
            return Some(false);
        }
        if let Some(c) = code("speech_download") {
            self.download(c, tx);
        } else if let Some(c) = code("speech_cancel") {
            if let Some((_, stop)) = self.running.get(c) {
                stop.store(true, Ordering::Relaxed);
            }
        } else if let Some(c) = code("speech_remove") {
            if let Err(e) = sp::remove(&sp::dir(), c) {
                self.errors.insert(c, e);
            }
            sp::remove_voice(&sp::voice_dir(), c);
            *reload = true;
        } else if let Some(on) = v["speak_answers"].as_bool() {
            if let Err(e) = Settings::save([("speak_answers".to_string(), on.into())]) {
                eprintln!("taunus-voice: saving speak_answers: {e}");
            }
            if on {
                self.voices(tx);
            }
        } else if let Some(c) = code("speech_active") {
            match sp::set_active(c, v["on"].as_bool().unwrap_or(true)) {
                Ok(_) => {
                    *reload = true;
                    if sp::speak_answers(&Settings::load()) {
                        self.voices(tx);
                    }
                }
                Err(e) => drop(self.errors.insert(c, e)),
            }
        } else {
            return None;
        }
        Some(true)
    }

    fn download(&mut self, code: &'static str, tx: &Sender<Ev>) {
        if self.running.contains_key(code) {
            return;
        }
        let Some(m) = sp::find(code) else { return };
        self.errors.remove(code);
        let stop = Arc::new(AtomicBool::new(false));
        self.running.insert(code, (0, stop.clone()));
        let tx = tx.clone();
        std::thread::spawn(move || {
            // the model (if it is not there yet), then the voice: one bar, shared by their sizes
            let model = !sp::installed(&sp::dir()).contains(&code);
            let voice = needs_voice(code).then(|| sp::voice(code)).flatten();
            let (a, b) = (if model { m.mb as u64 } else { 0 }, voice.map_or(0, |v| v.mb as u64));
            let mut last = 0u8;
            let mut bar = |base: u64, part: u64, got: u64, total: u64| {
                let done = base * 100 + (got * 100 * part).checked_div(total).unwrap_or(0);
                let p = (done / (a + b).max(1)).min(99) as u8;
                if p != last {
                    last = p;
                    let _ = tx.send(Ev::Speech(Dl::Progress(code, p)));
                }
                !stop.load(Ordering::Relaxed)
            };
            let mut r = Ok(());
            if model {
                eprintln!("taunus-voice: downloading the speech model {}", m.file);
                r = sp::download(&sp::dir(), m, &mut |g, t| bar(0, a, g, t));
            }
            if let (Ok(()), Some(v)) = (&r, voice) {
                eprintln!("taunus-voice: downloading the voice {}", v.path);
                // no voice is no reason to fail the language: it is only not read out
                if let Err(e) = sp::download_voice(&sp::voice_dir(), v, &mut |g, t| bar(a, b, g, t))
                {
                    eprintln!("taunus-voice: voice {code}: {e}");
                }
            }
            let _ = tx.send(Ev::Speech(Dl::Done(code, r)));
        });
    }

    /// A download's news. True: the language in use may be another now (a model arrived).
    pub fn on(&mut self, d: Dl) -> bool {
        match d {
            Dl::Progress(c, p) => {
                if let Some(r) = self.running.get_mut(c) {
                    r.0 = p;
                }
                false
            }
            Dl::Done(c, r) => {
                let stopped =
                    self.running.remove(c).is_some_and(|(_, s)| s.load(Ordering::Relaxed));
                match r {
                    Ok(()) => {
                        if let Err(e) = sp::set_active(c, true) {
                            eprintln!("taunus-voice: speech model {c} not taken into use: {e}");
                            self.errors.insert(c, e);
                        }
                        true
                    }
                    Err(_) if stopped => false,
                    Err(e) => {
                        eprintln!("taunus-voice: speech model {c}: {e}");
                        self.errors.insert(c, e);
                        false
                    }
                }
            }
        }
    }

    pub fn state(&self) -> Value {
        let dir = sp::dir();
        let have = sp::installed(&dir);
        let active = sp::active(&dir, &sp::chosen(&Settings::load()), &taunus_i18n::current());
        let models: Vec<Value> = sp::MODELS
            .iter()
            .map(|m| {
                json!({
                    "code": m.code, "name": m.name,
                    "mb": m.mb + sp::voice(m.code).map_or(0, |v| v.mb),
                    "installed": have.contains(&m.code),
                    "active": active.contains(&m.code),
                    "percent": self.running.get(m.code).map_or(-1, |r| r.0 as i64),
                    "error": self.errors.get(m.code).cloned().unwrap_or_default(),
                })
            })
            .collect();
        let speak = sp::speak_answers(&Settings::load());
        json!({ "speech": { "max": sp::MAX_ACTIVE, "speak": speak, "models": models } })
    }
}

/// The language has a voice to download that is not on the device yet.
fn needs_voice(code: &str) -> bool {
    sp::voice(code).is_some() && sp::voice_files(&sp::voice_dir(), code).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The only test here that reads the XDG variables.
    #[test]
    fn an_unsaved_choice_is_reported() {
        let root = std::env::temp_dir().join(format!("taunus-voice-test-{}", std::process::id()));
        for d in ["am", "conf"] {
            std::fs::create_dir_all(root.join("data/taunus/models/vosk/en").join(d)).unwrap();
        }
        // a file where the config directory would be: nothing can be saved
        std::fs::write(root.join("config"), "").unwrap();
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        assert_eq!(sp::installed(&sp::dir()), ["en"]);

        let mut m = Models::default();
        // en is the one in use without a choice, so turning it on saves the list
        assert!(m.on(Dl::Done("en", Ok(()))));
        let failed = m.errors.contains_key("en");
        std::fs::remove_dir_all(&root).unwrap();
        assert!(failed);
    }
}
