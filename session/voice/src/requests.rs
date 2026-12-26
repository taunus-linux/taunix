//! What clients ask for (the socket's requests).
use crate::assistant::{Assistant, Turn};
use crate::{tts, SttCmd};
use serde_json::Value;
use std::sync::atomic::Ordering;

impl Assistant {
    pub fn on_request(&mut self, id: u64, v: Value) {
        let mut reload = false;
        match self.models.request(&v, &self.tx, &mut reload) {
            Some(true) => self.clients.send(self.models.state()),
            // only this client asked
            Some(false) => self.clients.send_to(id, self.models.state()),
            None => {}
        }
        if reload {
            self.reload_stt();
        }
        if let Some(l) = v["llm"].as_str() {
            self.clients.set_llm(id, l);
        }
        if let Some(f) = v["feed"].as_str() {
            self.take_feed(f);
        }
        if v["quiet"].as_bool() == Some(true) && self.state == "speaking" {
            let _ = self.speaker.send(tts::Say::Stop);
            self.set_state("done");
        }
        if v["cancel"].as_bool() == Some(true) && self.state != "idle" && self.state != "done" {
            self.cancel();
        }
    }

    fn take_feed(&mut self, file: &str) {
        match std::fs::read(file) {
            Ok(b) => self.feed.extend(b.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]))),
            Err(e) => eprintln!("taunus-voice: feed {file}: {e}"),
        }
    }

    /// Drops the question in progress.
    fn cancel(&mut self) {
        eprintln!("taunus-voice: cancelled");
        if self.turn.recording.is_some() {
            let _ = self.stt.send(SttCmd::Abort);
        }
        self.turn.stop.store(true, Ordering::Relaxed);
        let _ = self.speaker.send(tts::Say::Stop);
        self.turns += 1;
        self.turn = Turn { n: self.turns, ..Default::default() };
        self.server = None;
        self.set_state("idle");
        self.wake.reset();
    }
}
