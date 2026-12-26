//! From the question's words to the answer: the online assistant or the model on the device, and
//! reading it out.
use crate::assistant::{Assistant, Turn};
use crate::online::ask_online;
use crate::{llm, tts, Ev};
use std::sync::mpsc::Sender;
use std::sync::Arc;

impl Assistant {
    /// Loads the model on the device for the current question; `Ev::LlmReady` follows.
    pub fn load_llm(&mut self, m: &'static llm::Model) {
        self.llm_loading = Some(self.turn.n);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Ev::LlmReady(llm::start_ready(m, "taunus-voice")));
        });
    }

    pub fn on_text(&mut self, r: Result<(&'static str, String), String>) {
        self.turn.transcribing = false;
        self.wake.reset();
        match r {
            Ok((lang, text)) if !text.is_empty() => {
                eprintln!("taunus-voice: heard {text:?} ({lang})");
                self.turn.lang = lang;
                self.clients.send(serde_json::json!({ "heard": text }));
                if !self.turn.online
                    && self.server.is_none()
                    && self.llm_loading.is_none()
                    && llm::installed().is_none()
                {
                    self.clients
                        .send(serde_json::json!({ "error": taunus_i18n::t!("voice.no-model") }));
                    self.set_state("idle");
                } else {
                    self.turn.question = Some(text);
                    self.set_state("thinking");
                }
            }
            Ok(_) => {
                eprintln!("taunus-voice: heard nothing");
                self.set_state("idle");
            }
            Err(e) => {
                eprintln!("taunus-voice: {e}");
                self.clients.send(serde_json::json!({ "error": e }));
                self.set_state("idle");
            }
        }
    }

    pub fn on_llm_ready(&mut self, r: Result<llm::Server, String>) {
        self.llm_loading = None;
        match r {
            Ok(s) => self.server = Some(Arc::new(s)),
            Err(e) => {
                eprintln!("taunus-voice: language model: {e}");
                if self.turn.question.is_some() {
                    self.clients.send(serde_json::json!({
                        "error": taunus_i18n::t!("voice.model-not-started", e)
                    }));
                    self.turn.question = None;
                    self.set_state("idle");
                }
            }
        }
    }

    pub fn on_answer(&mut self, n: u64, text: String) {
        if n == self.turn.n {
            self.turn.answer = llm::text::display(&text);
            self.clients.send(serde_json::json!({ "answer": self.turn.answer }));
        }
    }

    pub fn on_online_failed(&mut self, n: u64, q: String, e: String) {
        if n != self.turn.n {
            return;
        }
        self.turn.answering = false;
        eprintln!("taunus-voice: online assistant: {e}");
        // offline or refused: the model on the device answers instead, if there is one
        match llm::installed() {
            Some(m) if self.turn.online => {
                self.turn.online = false;
                self.turn.question = Some(q);
                if self.server.is_none() && self.llm_loading.is_none() {
                    self.load_llm(m);
                }
            }
            _ => {
                self.clients.send(serde_json::json!({ "error": e }));
                self.set_state("done");
            }
        }
    }

    pub fn on_answer_done(&mut self, n: u64, r: Result<(), String>) {
        if n != self.turn.n {
            return;
        }
        self.turn.answering = false;
        let spoken = match r {
            Err(e) => {
                self.clients.send(serde_json::json!({ "error": e }));
                false
            }
            Ok(()) => speak(&self.speaker, &self.turn),
        };
        self.set_state(if spoken { "speaking" } else { "done" });
    }

    /// Online assistant: the question goes to taunus-accountsd.
    pub fn ask_online_assistant(&mut self) {
        if !self.turn.online {
            return;
        }
        let Some(q) = self.turn.question.take() else { return };
        self.turn.answering = true;
        self.set_state("answering");
        let (tx, n) = (self.tx.clone(), self.turn.n);
        std::thread::spawn(move || match ask_online(&q) {
            Ok(a) => {
                let _ = tx.send(Ev::Answer(n, a));
                let _ = tx.send(Ev::AnswerDone(n, Ok(())));
            }
            Err(e) => {
                let _ = tx.send(Ev::OnlineFailed(n, q, e));
            }
        });
    }

    /// The question is in and the model is up: answer.
    pub fn answer_locally(&mut self) {
        let Some(s) = self.server.clone() else { return };
        let Some(q) = self.turn.question.take() else { return };
        self.turn.answering = true;
        self.set_state("answering");
        let (tx, n, stop) = (self.tx.clone(), self.turn.n, self.turn.stop.clone());
        let extra = llm::installed().map(|m| m.extra).unwrap_or("");
        std::thread::spawn(move || {
            let convo = [("system".to_string(), llm::system_prompt()), ("user".to_string(), q)];
            let mut answer = String::new();
            let r = s.chat(
                &convo,
                extra,
                &stop,
                |piece| {
                    answer.push_str(piece);
                    let _ = tx.send(Ev::Answer(n, answer.clone()));
                },
                |_, _, _| {},
            );
            let _ = tx.send(Ev::AnswerDone(n, r.map(|_| ())));
        });
    }
}

/// Reads the turn's answer out, if Settings wants that and its language has a voice.
fn speak(speaker: &Sender<tts::Say>, turn: &Turn) -> bool {
    let on = taunus_speech::speak_answers(&taunus_core::settings::Settings::load());
    if !on || turn.answer.trim().is_empty() || !tts::can_speak(turn.lang) {
        return false;
    }
    speaker.send(tts::Say::Speak(turn.n, turn.lang, turn.answer.clone())).is_ok()
}
