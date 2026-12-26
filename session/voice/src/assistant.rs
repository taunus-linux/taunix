//! The event loop's state: the current question (`Turn`), what is loaded, and where each event
//! goes.
use crate::clients::Clients;
use crate::endpoint::{Endpoint, Floor};
use crate::{llm, speech, tts, wake, Ev, SttCmd};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Instant;

/// One question from wake word to answer. `n` tells late events of an earlier one apart.
#[derive(Default)]
pub struct Turn {
    pub n: u64,
    pub recording: Option<(Vec<i16>, Endpoint)>,
    pub transcribing: bool,
    pub question: Option<String>,
    pub answering: bool,
    pub stop: Arc<AtomicBool>,
    /// answered by the online assistant (Claude / Home Assistant through taunus-accountsd)
    pub online: bool,
    /// the question's language (the answer is read out in it) and the answer so far
    pub lang: &'static str,
    pub answer: String,
}

pub struct Assistant {
    pub tx: Sender<Ev>,
    pub stt: Sender<SttCmd>,
    pub speaker: Sender<tts::Say>,
    pub wake: wake::Wake,
    pub models: speech::Models,
    pub clients: Clients,
    pub floor: Floor,
    pub state: &'static str,
    pub turn: Turn,
    pub turns: u64,
    /// our language model: loading (for the question of that turn) / loaded
    pub llm_loading: Option<u64>,
    pub server: Option<Arc<llm::Server>>,
    stt_wanted: bool,
    pub debug: bool,
    pub last_log: Instant,
    pub best: f32,
    /// test audio that replaces the microphones' (`--feed`)
    pub feed: VecDeque<i16>,
}

impl Assistant {
    pub fn new(
        tx: Sender<Ev>,
        stt: Sender<SttCmd>,
        speaker: Sender<tts::Say>,
        wake: wake::Wake,
        models: speech::Models,
    ) -> Assistant {
        Assistant {
            tx,
            stt,
            speaker,
            wake,
            models,
            clients: Clients::default(),
            floor: Floor(-60.0),
            state: "idle",
            turn: Turn::default(),
            turns: 0,
            llm_loading: None,
            server: None,
            stt_wanted: false,
            debug: std::env::var_os("TAUNUS_VOICE_DEBUG").is_some(),
            last_log: Instant::now(),
            best: 0.0,
            feed: VecDeque::new(),
        }
    }

    pub fn set_state(&mut self, state: &'static str) {
        self.state = state;
        self.clients.send(serde_json::json!({ "voice": state }));
    }

    pub fn handle(&mut self, ev: Ev) {
        match ev {
            Ev::Audio(pcm) => self.on_audio(pcm),
            Ev::Client(s) => self.clients.add(s, &self.tx, self.state),
            Ev::Msg(id, v) => self.on_request(id, v),
            Ev::Gone(id) => self.clients.remove(id),
            Ev::Spoken(n) => {
                if n == self.turn.n && self.state == "speaking" {
                    self.set_state("done");
                }
            }
            Ev::Speech(d) => {
                if self.models.on(d) && self.stt_wanted {
                    let _ = self.stt.send(SttCmd::Load);
                }
                self.clients.send(self.models.state());
            }
            Ev::SttLoaded(r) => {
                if let Err(e) = r {
                    eprintln!("taunus-voice: speech recognition: {e}");
                }
            }
            Ev::Text(r) => self.on_text(r),
            Ev::LlmReady(r) => self.on_llm_ready(r),
            Ev::Answer(n, text) => self.on_answer(n, text),
            Ev::OnlineFailed(n, q, e) => self.on_online_failed(n, q, e),
            Ev::AnswerDone(n, r) => self.on_answer_done(n, r),
        }
    }

    /// After every event: answer what can be answered, then load or unload the models.
    pub fn settle(&mut self) {
        self.ask_online_assistant();
        self.answer_locally();
        // nothing left to answer: unload our model
        let busy = self.turn.recording.is_some()
            || self.turn.transcribing
            || self.turn.question.is_some()
            || self.turn.answering;
        if !busy && self.server.is_some() {
            eprintln!("taunus-voice: unloading the language model");
            self.server = None;
        }
        // (a model still loading for a question that never came is dropped here once it arrives)

        // speech recognition in memory unless a language model is (and no question is in flight)
        let llm_in_memory = self.server.is_some() || self.clients.llm_ready();
        let want = self.turn.recording.is_some() || self.turn.transcribing || !llm_in_memory;
        if want != self.stt_wanted {
            self.stt_wanted = want;
            eprintln!(
                "taunus-voice: {} speech recognition",
                if want { "loading" } else { "unloading" }
            );
            let _ = self.stt.send(if want { SttCmd::Load } else { SttCmd::Unload });
        }
    }

    /// The languages or the one in use changed: load them again if they are in memory.
    pub fn reload_stt(&self) {
        if self.stt_wanted {
            let _ = self.stt.send(SttCmd::Load);
        }
    }
}
