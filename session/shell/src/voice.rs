//! The voice assistant's panel on the home screen. taunus-voice hears the wake word, records,
//! transcribes and answers; the shell connects to its socket, goes home, ends the apps (they stay
//! in Recents) and shows what happens. Dismissing the panel or a locked device cancels the
//! question.
use crate::{later, with, Shell};
use slint::ComponentHandle;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use taunus_i18n::t;

/// Shown after an answer is complete, then the panel goes.
const LINGER: Duration = Duration::from_secs(12);

#[derive(Default)]
pub struct Panel {
    shown: bool,
    conn: Arc<Mutex<Option<UnixStream>>>,
    hide: Option<slint::Timer>,
}

fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-voice.sock")
}

impl Shell {
    pub fn setup_voice(&mut self) {
        self.w.home.on_voice_dismiss(|| later(|sh| sh.voice_dismiss()));
        self.w
            .home
            .on_voice_quiet(|| later(|sh| sh.voice_send(serde_json::json!({ "quiet": true }))));
        let conn = self.voice.conn.clone();
        let spawned =
            std::thread::Builder::new().name("taunus-voice-client".into()).spawn(move || loop {
                if let Ok(s) = UnixStream::connect(socket()) {
                    if let Ok(w) = s.try_clone() {
                        *conn.lock().unwrap() = Some(w);
                    }
                    for line in BufReader::new(s).lines() {
                        let Ok(line) = line else { break };
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                            continue;
                        };
                        let _ = slint::invoke_from_event_loop(move || {
                            with(|sh| sh.voice_event(v));
                        });
                    }
                    *conn.lock().unwrap() = None;
                }
                std::thread::sleep(Duration::from_secs(2));
            });
        crate::report::check("voice client thread", spawned);
    }

    fn voice_send(&self, v: serde_json::Value) {
        if let Some(s) = self.voice.conn.lock().unwrap().as_mut() {
            let sent = s.write_all(format!("{v}\n").as_bytes());
            crate::report::check("taunus-voice", sent);
        }
    }

    fn voice_event(&mut self, v: serde_json::Value) {
        let home = self.w.home.clone_strong();
        if let Some(state) = v["voice"].as_str() {
            // recording a question uses the microphones; listening for the wake word does not count
            let rec = state == "listening";
            if rec != self.privacy.voice_mic {
                self.privacy.voice_mic = rec;
                self.privacy_apply();
            }
            home.set_voice_speaking(state == "speaking");
            match state {
                "listening" => {
                    if self.lock.locked {
                        self.voice_send(serde_json::json!({ "cancel": true }));
                        return;
                    }
                    // a fresh question: the screen comes on (dark or always-on display), home, and
                    // the apps make room for the model
                    if self.nav.state == taunus_nav::State::Off {
                        self.screen_on();
                    }
                    if self.nav.state != taunus_nav::State::Home {
                        self.go_home(false);
                    }
                    self.end_all();
                    home.set_voice_heard("".into());
                    home.set_voice_answer("".into());
                    home.set_voice_status(t!("voice.listening").into());
                    self.voice_show(true);
                }
                "transcribing" if self.voice.shown => {
                    home.set_voice_status(t!("voice.listening").into())
                }
                "thinking" if self.voice.shown => {
                    home.set_voice_status(t!("voice.thinking").into())
                }
                "answering" if self.voice.shown => home.set_voice_status("".into()),
                // the panel stays while the answer is read out; it goes a while after "done"
                "speaking" if self.voice.shown => self.voice.hide = None,
                "done" if self.voice.shown => self.voice_linger(),
                "idle" if self.voice.shown => {
                    // nothing was said, or cancelled
                    let failed = home.get_voice_status() == t!("voice.sorry");
                    if home.get_voice_heard().is_empty() && !failed {
                        self.voice_show(false);
                    } else {
                        self.voice_linger();
                    }
                }
                _ => {}
            }
        }
        if !self.voice.shown {
            return;
        }
        if let Some(t) = v["heard"].as_str() {
            home.set_voice_heard(t.into());
        }
        if let Some(t) = v["answer"].as_str() {
            home.set_voice_answer(t.into());
        }
        if let Some(e) = v["error"].as_str() {
            home.set_voice_status(t!("voice.sorry").into());
            home.set_voice_answer(e.into());
        }
    }

    fn voice_linger(&mut self) {
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, LINGER, || later(|sh| sh.voice_show(false)));
        self.voice.hide = Some(t);
    }

    fn voice_show(&mut self, on: bool) {
        self.voice.shown = on;
        self.voice.hide = None;
        self.w.home.set_voice_shown(on);
    }

    pub fn voice_dismiss(&mut self) {
        self.voice_send(serde_json::json!({ "cancel": true }));
        self.voice_show(false);
    }
}
