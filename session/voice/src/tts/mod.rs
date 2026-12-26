//! Spoken answers: the answer goes sentence by sentence through espeak-ng (phonemes) and the
//! language's Piper voice (taunus-speech `voices`) on one thread; each sentence plays while the
//! next is made. The voice stays loaded for a while after speaking, then goes (it takes ~100 MB).
mod espeak;
mod piper;
mod play;

use crate::Ev;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use taunus_speech as sp;

pub enum Say {
    /// turn, language (speech model code), text
    Speak(u64, &'static str, String),
    Stop,
}

/// How long an unused voice stays in memory.
const KEEP: Duration = Duration::from_secs(120);

/// The speaker thread; it sends `Ev::Spoken(turn)` when an answer has been spoken (or stopped, or
/// failed).
pub fn spawn(tx: Sender<Ev>) -> Sender<Say> {
    let (stx, srx) = channel::<Say>();
    std::thread::spawn(move || {
        let mut voice: Option<(&'static str, piper::Voice)> = None;
        let mut stop = Arc::new(AtomicBool::new(false));
        // a command that came while an answer was being made
        let mut next: Option<Say> = None;
        loop {
            let cmd = match next.take().map_or_else(|| srx.recv_timeout(KEEP), Ok) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => {
                    voice = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            match cmd {
                Say::Stop => stop.store(true, Ordering::Relaxed),
                Say::Speak(n, lang, text) => {
                    stop.store(true, Ordering::Relaxed);
                    stop = Arc::new(AtomicBool::new(false));
                    if voice.as_ref().is_none_or(|(c, _)| *c != lang) {
                        // the old one goes first (memory)
                        drop(voice.take());
                        voice = load(lang)
                            .map(|v| (lang, v))
                            .map_err(|e| eprintln!("taunus-voice: speech output: {e}"))
                            .ok();
                    }
                    let Some((_, v)) = voice.as_mut() else {
                        let _ = tx.send(Ev::Spoken(n));
                        continue;
                    };
                    let done = tx.clone();
                    let player = play::start(v.cfg.rate, stop.clone(), move || {
                        drop(done.send(Ev::Spoken(n)))
                    });
                    for s in sentences(&text) {
                        // a newer Speak or a Stop waiting: this answer is over
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        match say(v, &s) {
                            Ok(pcm) => {
                                if player.send(pcm).is_err() {
                                    break;
                                }
                            }
                            Err(e) => eprintln!("taunus-voice: speech output: {e}"),
                        }
                        if let Ok(c) = srx.try_recv() {
                            stop.store(true, Ordering::Relaxed);
                            next = Some(c);
                        }
                    }
                }
            }
        }
    });
    stx
}

/// The language has a voice on the device.
pub fn can_speak(lang: &str) -> bool {
    sp::voice_files(&sp::voice_dir(), lang).is_some()
}

fn load(lang: &str) -> Result<piper::Voice, String> {
    let (m, c) =
        sp::voice_files(&sp::voice_dir(), lang).ok_or_else(|| format!("no voice for {lang}"))?;
    let t = std::time::Instant::now();
    let v = piper::Voice::load(&m, &c)?;
    eprintln!("taunus-voice: voice {lang} loaded in {} ms", t.elapsed().as_millis());
    Ok(v)
}

fn say(v: &mut piper::Voice, sentence: &str) -> Result<Vec<i16>, String> {
    let ph = match &v.cfg.espeak {
        Some(e) => espeak::phonemes(e, sentence)?,
        None => sentence.to_lowercase(),
    };
    let mut pcm = v.synth(&ph)?;
    // a short pause between sentences
    pcm.extend(std::iter::repeat_n(0, v.cfg.rate as usize / 5));
    Ok(pcm)
}

/// The answer in sentences (and lines: lists, headings); what is not words (links, code marks) is
/// left out.
fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim().trim_start_matches(['-', '*', '•', '#', '>']).trim();
        let mut cur = String::new();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if !matches!(c, '`' | '*' | '_' | '#') {
                cur.push(c);
            }
            let end = matches!(c, '.' | '!' | '?' | '。' | '！' | '？')
                && chars.peek().is_none_or(|n| n.is_whitespace());
            if end && cur.trim().chars().count() > 1 {
                out.push(cur.trim().to_string());
                cur.clear();
            }
        }
        if cur.trim().chars().any(char::is_alphanumeric) {
            out.push(cur.trim().to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn sentences() {
        let s = super::sentences(
            "It is **sunny** today. About 21 °C!\n\n- Wind: 3.5 km/h\n- Rain: none\n`code`",
        );
        assert_eq!(
            s,
            ["It is sunny today.", "About 21 °C!", "Wind: 3.5 km/h", "Rain: none", "code"]
        );
        assert!(super::sentences("  \n---\n").is_empty());
    }
}
