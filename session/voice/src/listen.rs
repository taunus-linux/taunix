//! The microphones' audio: waiting for the wake word, then recording the question.
use crate::assistant::{Assistant, Turn};
use crate::endpoint::{self, Endpoint, Verdict};
use crate::online::online_assistant;
use crate::{tts, SttCmd};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const THRESHOLD: f32 = 0.5;

impl Assistant {
    pub fn on_audio(&mut self, mut pcm: Vec<i16>) {
        if !self.feed.is_empty() {
            for s in pcm.iter_mut() {
                *s = self.feed.pop_front().unwrap_or(0);
            }
        }
        let db = endpoint::level(&pcm);
        if self.turn.recording.is_some() {
            self.record(pcm, db);
        } else if !self.turn.transcribing {
            self.listen(&pcm, db);
        }
    }

    /// Another 80 ms of the question.
    fn record(&mut self, pcm: Vec<i16>, db: f32) {
        let Some((buf, ep)) = self.turn.recording.as_mut() else { return };
        buf.extend_from_slice(&pcm);
        let _ = self.stt.send(SttCmd::Audio(pcm));
        match ep.frame(db, self.floor.0) {
            Verdict::Continue => {}
            Verdict::Nothing => {
                eprintln!("taunus-voice: nothing said");
                self.turn.recording = None;
                let _ = self.stt.send(SttCmd::Abort);
                self.set_state("idle");
                self.wake.reset();
            }
            Verdict::Done => {
                let samples = self.turn.recording.take().map_or(0, |(buf, _)| buf.len());
                eprintln!("taunus-voice: question of {:.1} s", samples as f32 / 16000.0);
                self.turn.transcribing = true;
                self.set_state("transcribing");
                let _ = self.stt.send(SttCmd::End);
            }
        }
    }

    /// Waiting for the wake word.
    fn listen(&mut self, pcm: &[i16], db: f32) {
        self.floor.update(db);
        match self.wake.step(pcm) {
            Ok(Some(score)) => {
                self.best = self.best.max(score);
                if score >= THRESHOLD {
                    eprintln!("taunus-voice: wake word ({score:.2}), floor {:.0} dB", self.floor.0);
                    self.new_question();
                }
            }
            Ok(None) => {}
            Err(e) => eprintln!("taunus-voice: wake word: {e}"),
        }
        if self.debug && self.last_log.elapsed() > Duration::from_secs(2) {
            eprintln!(
                "taunus-voice: level {db:.0} dB, floor {:.0} dB, best score {:.3}",
                self.floor.0, self.best
            );
            self.best = 0.0;
            self.last_log = Instant::now();
        }
    }

    /// The wake word was heard.
    fn new_question(&mut self) {
        self.wake.reset();
        // a new question replaces one still being answered (or read out)
        self.turn.stop.store(true, Ordering::Relaxed);
        let _ = self.speaker.send(tts::Say::Stop);
        self.turns += 1;
        let online = online_assistant();
        self.turn = Turn {
            n: self.turns,
            recording: Some((Vec::new(), Endpoint::default())),
            online,
            ..Default::default()
        };
        self.set_state("listening");
        let _ = self.stt.send(SttCmd::Begin);
        if !online && self.server.is_none() && self.llm_loading.is_none() {
            if let Some(m) = crate::llm::installed() {
                self.load_llm(m);
            }
        }
    }
}
