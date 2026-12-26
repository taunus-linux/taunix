//! Hearing a question in one of up to two languages (taunus-speech `in_use`): each language has a lane, a thread
//! with its model on the big cores. While the question is spoken every lane gets the audio (Vosk recognises as it
//! goes), so at its end each has its words at once; the lane that heard the most speech, and was surest of it
//! (`stt::Heard::score`), gives the text.
use crate::{pin, stt, Ev, BIG_CORES};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;
use taunus_speech as sp;

pub enum SttCmd {
    /// load the languages in use (again, if they changed)
    Load,
    Unload,
    /// a question starts: its audio follows, then End (or Abort: nothing said, cancelled)
    Begin,
    Audio(Vec<i16>),
    Abort,
    End,
}

enum LaneCmd {
    Begin,
    Audio(Vec<i16>),
    Abort,
    End(Sender<(&'static str, Result<stt::Heard, String>)>),
}

struct Lane {
    code: &'static str,
    tx: Sender<LaneCmd>,
}

impl Lane {
    /// Loads the model on its own thread (lanes load side by side); commands wait for it.
    fn spawn(code: &'static str, path: PathBuf) -> Lane {
        let (tx, rx) = channel::<LaneCmd>();
        std::thread::spawn(move || lane(code, path, rx));
        Lane { code, tx }
    }
}

fn lane(code: &'static str, path: PathBuf, rx: Receiver<LaneCmd>) {
    pin(BIG_CORES);
    let t = Instant::now();
    let model = stt::Stt::load(&path);
    match &model {
        Ok(_) => eprintln!(
            "taunus-voice: speech recognition {code} loaded in {} ms",
            t.elapsed().as_millis()
        ),
        Err(e) => eprintln!("taunus-voice: speech recognition {code}: {e}"),
    }
    let mut rec: Option<stt::Rec> = None;
    // the sender gone (Unload, other languages): the model goes with the thread
    for cmd in rx {
        match cmd {
            LaneCmd::Begin => rec = model.as_ref().ok().and_then(|m| stt::Rec::new(m).ok()),
            LaneCmd::Audio(pcm) => {
                if let Some(r) = rec.as_mut() {
                    r.feed(&pcm);
                }
            }
            LaneCmd::Abort => rec = None,
            LaneCmd::End(reply) => {
                let r = match (rec.take(), &model) {
                    (Some(r), _) => Ok(r.finish()),
                    (None, Err(e)) => Err(e.clone()),
                    (None, Ok(_)) => Err("speech recognition failed".into()),
                };
                let _ = reply.send((code, r));
            }
        }
    }
}

/// The lanes of the languages in use; Load and Begin bring them in step with the settings.
pub fn spawn_stt(tx: Sender<Ev>) -> Sender<SttCmd> {
    let (ctx, crx) = channel::<SttCmd>();
    std::thread::spawn(move || {
        let mut lanes: Vec<Lane> = Vec::new();
        let mut began = Instant::now();
        let sync = |lanes: &mut Vec<Lane>| -> Result<(), String> {
            let want = sp::in_use();
            lanes.retain(|l| want.iter().any(|(c, _)| *c == l.code));
            for (c, p) in want {
                if !lanes.iter().any(|l| l.code == c) {
                    lanes.push(Lane::spawn(c, p));
                }
            }
            if lanes.is_empty() {
                Err(taunus_i18n::t!("voice.no-speech-model"))
            } else {
                Ok(())
            }
        };
        let send = |lanes: &[Lane], c: &dyn Fn() -> LaneCmd| {
            lanes.iter().for_each(|l| drop(l.tx.send(c())))
        };
        for cmd in crx {
            match cmd {
                SttCmd::Load => {
                    let r = sync(&mut lanes);
                    let _ = tx.send(Ev::SttLoaded(r));
                }
                SttCmd::Unload => lanes.clear(),
                SttCmd::Begin => {
                    if lanes.is_empty() {
                        let _ = sync(&mut lanes);
                    }
                    began = Instant::now();
                    send(&lanes, &|| LaneCmd::Begin);
                }
                SttCmd::Audio(pcm) => send(&lanes, &|| LaneCmd::Audio(pcm.clone())),
                SttCmd::Abort => send(&lanes, &|| LaneCmd::Abort),
                SttCmd::End => {
                    let t = Instant::now();
                    let (rtx, rrx) = channel();
                    send(&lanes, &|| LaneCmd::End(rtx.clone()));
                    drop(rtx);
                    let results: Vec<_> = rrx.iter().collect();
                    for (c, r) in &results {
                        if let Ok(h) = r {
                            eprintln!(
                                "taunus-voice: {c} heard {:?} (score {:.2})",
                                h.text, h.score
                            );
                        }
                    }
                    let r = pick(results);
                    eprintln!(
                        "taunus-voice: recognised in {} ms after the end ({} ms in all)",
                        t.elapsed().as_millis(),
                        began.elapsed().as_millis()
                    );
                    let _ = tx.send(Ev::Text(r.map(|(c, h)| (c, h.text))));
                }
            }
        }
    });
    ctx
}

/// The surest language's words; an error only when no lane worked (none: no model on the device).
fn pick(
    results: Vec<(&'static str, Result<stt::Heard, String>)>,
) -> Result<(&'static str, stt::Heard), String> {
    let mut err = None;
    let mut best: Option<(&'static str, stt::Heard)> = None;
    for (c, r) in results {
        match r {
            // the first language (the one chosen first) wins a tie
            Ok(h) if best.as_ref().map_or(true, |(_, b)| h.score > b.score) => best = Some((c, h)),
            Ok(_) => {}
            Err(e) => err = Some(e),
        }
    }
    best.ok_or_else(|| err.unwrap_or_else(|| taunus_i18n::t!("voice.no-speech-model")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(text: &str, score: f32) -> Result<stt::Heard, String> {
        Ok(stt::Heard { text: text.into(), score })
    }

    #[test]
    fn surest_language_wins() {
        let r =
            pick(vec![("en", h("Was ist das wetter", 0.4)), ("de", h("Wie ist das Wetter", 1.7))])
                .unwrap();
        assert_eq!(r.0, "de");
        assert_eq!(
            pick(vec![("en", h("Hi", 0.5)), ("de", h("Hai", 0.5))]).unwrap().0,
            "en",
            "a tie: the first"
        );
        assert_eq!(pick(vec![("en", Err("x".into())), ("de", h("Hallo", 0.3))]).unwrap().0, "de");
        assert!(pick(vec![("en", Err("broken".into()))]).is_err());
    }
}
