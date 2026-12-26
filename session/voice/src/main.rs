//! taunus-voice: the session's voice assistant (started by labwc autostart, runs as the user).
//!
//! * listens to the microphones all the time (PipeWire's default source, 16 kHz mono via pw-record)
//!   for the wake word ("Hey Jarvis", see `wake`), on the little cores;
//! * after the wake word: starts the language model (`taunus_llm`) while the user is still speaking,
//!   records the question until the user stops (`endpoint`), transcribes it (`stt`) and answers it.
//!   The shell shows all of this in its voice panel on the home screen (it goes home and ends the
//!   apps when it hears the wake word, so the model has the memory).
//!
//! Memory: the speech recognition model stays loaded, except while a language model is in memory:
//! ours (from "ready" until the answer is done; later: until it has been spoken) or Chat's (Chat
//! reports `{"llm":"ready"}` and stays connected; its connection closing means its model is gone).
//! A question that is being recorded or transcribed keeps speech recognition until it is through.
//!
//! Socket $XDG_RUNTIME_DIR/taunus-voice.sock, one JSON object per line, sent to every client:
//! `{"voice":"listening"|"transcribing"|"thinking"|"answering"|"speaking"|"done"|"idle"}`, `{"heard":"..."}`,
//! `{"answer":"<the answer so far, plain text>"}`, `{"error":"..."}`.
//! From clients: `{"llm":"loading"|"ready"}` (Chat), `{"cancel":true}` (shell: panel dismissed or
//! the device is locked), `{"quiet":true}` (stop reading the answer out; see `tts`), and for tests `{"feed":"/path/16k-s16le-mono.raw"}`: that audio goes into the
//! pipeline in place of the microphones (`taunus-voice --feed FILE` sends it). Speech recognition languages
//! (Settings): see `speech`.
taunus_i18n::load!();
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use taunus_llm as llm;

mod endpoint;
mod io;
mod online;
mod recognize;
mod speech;
mod stt;
mod tts;
mod wake;

use endpoint::{Endpoint, Floor, Verdict};
use io::{spawn_mic, spawn_server};
use online::{ask_online, online_assistant};
use recognize::{spawn_stt, SttCmd};

const WAKE_DIR: &str = "/usr/share/taunus/voice";
const WAKE_MODEL: &str = "hey_jarvis_v0.1.onnx";
const THRESHOLD: f32 = 0.5;
const LITTLE_CORES: &[usize] = &[0, 1, 2, 3];
const BIG_CORES: &[usize] = &[4, 5, 6, 7];

enum Ev {
    Audio(Vec<i16>),
    Client(UnixStream),
    Msg(u64, serde_json::Value),
    Gone(u64),
    SttLoaded(Result<(), String>),
    Speech(speech::Dl),
    /// the question's words and the language they were heard in
    Text(Result<(&'static str, String), String>),
    LlmReady(Result<llm::Server, String>),
    Answer(u64, String),
    AnswerDone(u64, Result<(), String>),
    /// the online assistant could not answer (offline, refused key): (turn, question, why)
    OnlineFailed(u64, String, String),
    /// that turn's answer has been read out (or was stopped)
    Spoken(u64),
}

pub fn socket_path() -> PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-voice.sock")
}

fn pin(cores: &[usize]) {
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for &c in cores {
            libc::CPU_SET(c, &mut set);
        }
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
    }
}

struct Client {
    id: u64,
    s: UnixStream,
    llm: String,
}

/// One question from wake word to answer. `n` tells late events of an earlier one apart.
#[derive(Default)]
struct Turn {
    n: u64,
    recording: Option<(Vec<i16>, Endpoint)>,
    transcribing: bool,
    question: Option<String>,
    answering: bool,
    stop: Arc<AtomicBool>,
    /// answered by the online assistant (Claude / Home Assistant through taunus-accountsd)
    online: bool,
    /// the question's language (the answer is read out in it) and the answer so far
    lang: &'static str,
    answer: String,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--feed") {
        let path = std::fs::canonicalize(args.get(2).map(String::as_str).unwrap_or(""))
            .unwrap_or_else(|e| {
                eprintln!("taunus-voice --feed FILE: {e}");
                std::process::exit(2)
            });
        let mut s = UnixStream::connect(socket_path()).unwrap_or_else(|e| {
            eprintln!("taunus-voice: {e}");
            std::process::exit(1)
        });
        let _ = s.write_all(format!("{}\n", serde_json::json!({ "feed": path })).as_bytes());
        return;
    }
    // one copy per session (two would both record and fight over the socket)
    let _lock = match taunus_core::paths::only_instance("taunus-voice") {
        Ok(Some(l)) => l,
        Ok(None) => {
            eprintln!("taunus-voice: already running");
            return;
        }
        Err(e) => {
            eprintln!("taunus-voice: lock: {e}");
            std::process::exit(1);
        }
    };
    pin(LITTLE_CORES);
    let (tx, rx) = channel::<Ev>();
    let wake_dir = std::env::var_os("TAUNUS_VOICE_WAKE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| WAKE_DIR.into());
    let mut wake = match wake::Wake::load(&wake_dir, WAKE_MODEL) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("taunus-voice: wake word model: {e}");
            std::process::exit(1);
        }
    };
    let stt = spawn_stt(tx.clone());
    let speaker = tts::spawn(tx.clone());
    let mut models = speech::Models::default();
    models.start(&tx);
    spawn_mic(tx.clone());
    spawn_server(tx.clone());

    let debug = std::env::var_os("TAUNUS_VOICE_DEBUG").is_some();
    let mut clients: Vec<Client> = Vec::new();
    let mut floor = Floor(-60.0);
    let mut state = "idle";
    let mut turn = Turn::default();
    let mut turns = 0u64;
    // our language model: loading (for the question of that turn) / loaded
    let mut llm_loading: Option<u64> = None;
    let mut server: Option<Arc<llm::Server>> = None;
    let mut stt_wanted = false;
    let mut last_log = Instant::now();
    let mut best = 0f32;
    let mut feed: std::collections::VecDeque<i16> = Default::default();

    let send = |clients: &mut Vec<Client>, msg: serde_json::Value| {
        let line = format!("{msg}\n");
        clients.retain_mut(|c| c.s.write_all(line.as_bytes()).is_ok());
    };
    macro_rules! set_state {
        ($s:expr) => {{
            state = $s;
            send(&mut clients, serde_json::json!({ "voice": state }));
        }};
    }

    loop {
        let Ok(ev) = rx.recv() else { break };
        match ev {
            Ev::Audio(mut pcm) => {
                if !feed.is_empty() {
                    for s in pcm.iter_mut() {
                        *s = feed.pop_front().unwrap_or(0);
                    }
                }
                let db = endpoint::level(&pcm);
                if let Some((buf, ep)) = turn.recording.as_mut() {
                    buf.extend_from_slice(&pcm);
                    let _ = stt.send(SttCmd::Audio(pcm.clone()));
                    match ep.frame(db, floor.0) {
                        Verdict::Continue => {}
                        Verdict::Nothing => {
                            eprintln!("taunus-voice: nothing said");
                            turn.recording = None;
                            let _ = stt.send(SttCmd::Abort);
                            set_state!("idle");
                            wake.reset();
                        }
                        Verdict::Done => {
                            let (buf, _) = turn.recording.take().unwrap();
                            eprintln!(
                                "taunus-voice: question of {:.1} s",
                                buf.len() as f32 / 16000.0
                            );
                            turn.transcribing = true;
                            set_state!("transcribing");
                            let _ = stt.send(SttCmd::End);
                        }
                    }
                } else if !turn.transcribing {
                    floor.update(db);
                    match wake.step(&pcm) {
                        Ok(Some(score)) => {
                            best = best.max(score);
                            if score >= THRESHOLD {
                                eprintln!(
                                    "taunus-voice: wake word ({score:.2}), floor {:.0} dB",
                                    floor.0
                                );
                                wake.reset();
                                // a new question replaces one still being answered (or read out)
                                turn.stop.store(true, Ordering::Relaxed);
                                let _ = speaker.send(tts::Say::Stop);
                                turns += 1;
                                let online = online_assistant();
                                turn = Turn {
                                    n: turns,
                                    recording: Some((Vec::new(), Endpoint::default())),
                                    online,
                                    ..Default::default()
                                };
                                set_state!("listening");
                                let _ = stt.send(SttCmd::Begin);
                                if !online && server.is_none() && llm_loading.is_none() {
                                    if let Some(m) = llm::installed() {
                                        llm_loading = Some(turns);
                                        let tx = tx.clone();
                                        std::thread::spawn(move || {
                                            let _ = tx.send(Ev::LlmReady(llm::start_ready(
                                                m,
                                                "taunus-voice",
                                            )));
                                        });
                                    }
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(e) => eprintln!("taunus-voice: wake word: {e}"),
                    }
                    if debug && last_log.elapsed() > Duration::from_secs(2) {
                        eprintln!(
                            "taunus-voice: level {db:.0} dB, floor {:.0} dB, best score {best:.3}",
                            floor.0
                        );
                        best = 0.0;
                        last_log = Instant::now();
                    }
                }
            }
            Ev::Client(s) => {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                if let Ok(r) = s.try_clone() {
                    let tx = tx.clone();
                    std::thread::spawn(move || {
                        for line in BufReader::new(r).lines() {
                            let Ok(line) = line else { break };
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                                let _ = tx.send(Ev::Msg(id, v));
                            }
                        }
                        let _ = tx.send(Ev::Gone(id));
                    });
                }
                let mut c = vec![Client { id, s, llm: String::new() }];
                send(&mut c, serde_json::json!({ "voice": state }));
                clients.append(&mut c);
            }
            Ev::Msg(id, v) => {
                let mut reload = false;
                match models.request(&v, &tx, &mut reload) {
                    Some(true) => send(&mut clients, models.state()),
                    // only this client asked
                    Some(false) => {
                        if let Some(c) = clients.iter_mut().find(|c| c.id == id) {
                            let _ = c.s.write_all(format!("{}\n", models.state()).as_bytes());
                        }
                    }
                    None => {}
                }
                if reload && stt_wanted {
                    let _ = stt.send(SttCmd::Load);
                }
                if let Some(l) = v["llm"].as_str() {
                    if let Some(c) = clients.iter_mut().find(|c| c.id == id) {
                        c.llm = l.to_string();
                    }
                }
                if let Some(f) = v["feed"].as_str() {
                    match std::fs::read(f) {
                        Ok(b) => {
                            feed.extend(b.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])))
                        }
                        Err(e) => eprintln!("taunus-voice: feed {f}: {e}"),
                    }
                }
                if v["quiet"].as_bool() == Some(true) && state == "speaking" {
                    let _ = speaker.send(tts::Say::Stop);
                    set_state!("done");
                }
                if v["cancel"].as_bool() == Some(true) && state != "idle" && state != "done" {
                    eprintln!("taunus-voice: cancelled");
                    if turn.recording.is_some() {
                        let _ = stt.send(SttCmd::Abort);
                    }
                    turn.stop.store(true, Ordering::Relaxed);
                    let _ = speaker.send(tts::Say::Stop);
                    turns += 1;
                    turn = Turn { n: turns, ..Default::default() };
                    server = None;
                    set_state!("idle");
                    wake.reset();
                }
            }
            Ev::Gone(id) => clients.retain(|c| c.id != id),
            Ev::Spoken(n) => {
                if n == turn.n && state == "speaking" {
                    set_state!("done");
                }
            }
            Ev::Speech(d) => {
                if models.on(d) && stt_wanted {
                    let _ = stt.send(SttCmd::Load);
                }
                send(&mut clients, models.state());
            }
            Ev::SttLoaded(r) => {
                if let Err(e) = r {
                    eprintln!("taunus-voice: speech recognition: {e}");
                }
            }
            Ev::Text(r) => {
                turn.transcribing = false;
                wake.reset();
                match r {
                    Ok((lang, text)) if !text.is_empty() => {
                        eprintln!("taunus-voice: heard {text:?} ({lang})");
                        turn.lang = lang;
                        send(&mut clients, serde_json::json!({ "heard": text }));
                        if !turn.online
                            && server.is_none()
                            && llm_loading.is_none()
                            && llm::installed().is_none()
                        {
                            send(
                                &mut clients,
                                serde_json::json!({ "error": taunus_i18n::t!("voice.no-model") }),
                            );
                            set_state!("idle");
                        } else {
                            turn.question = Some(text);
                            set_state!("thinking");
                        }
                    }
                    Ok(_) => {
                        eprintln!("taunus-voice: heard nothing");
                        set_state!("idle");
                    }
                    Err(e) => {
                        eprintln!("taunus-voice: {e}");
                        send(&mut clients, serde_json::json!({ "error": e }));
                        set_state!("idle");
                    }
                }
            }
            Ev::LlmReady(r) => {
                llm_loading = None;
                match r {
                    Ok(s) => server = Some(Arc::new(s)),
                    Err(e) => {
                        eprintln!("taunus-voice: language model: {e}");
                        if turn.question.is_some() {
                            send(
                                &mut clients,
                                serde_json::json!({ "error": taunus_i18n::t!("voice.model-not-started", e) }),
                            );
                            turn.question = None;
                            set_state!("idle");
                        }
                    }
                }
            }
            Ev::Answer(n, text) => {
                if n == turn.n {
                    turn.answer = llm::text::display(&text);
                    send(&mut clients, serde_json::json!({ "answer": turn.answer }));
                }
            }
            Ev::OnlineFailed(n, q, e) => {
                if n == turn.n {
                    turn.answering = false;
                    eprintln!("taunus-voice: online assistant: {e}");
                    // offline or refused: the model on the device answers instead, if there is one
                    match llm::installed() {
                        Some(m) if turn.online => {
                            turn.online = false;
                            turn.question = Some(q);
                            if server.is_none() && llm_loading.is_none() {
                                llm_loading = Some(turn.n);
                                let tx = tx.clone();
                                std::thread::spawn(move || {
                                    let _ =
                                        tx.send(Ev::LlmReady(llm::start_ready(m, "taunus-voice")));
                                });
                            }
                        }
                        _ => {
                            send(&mut clients, serde_json::json!({ "error": e }));
                            set_state!("done");
                        }
                    }
                }
            }
            Ev::AnswerDone(n, r) => {
                if n == turn.n {
                    turn.answering = false;
                    let spoken = match r {
                        Err(e) => {
                            send(&mut clients, serde_json::json!({ "error": e }));
                            false
                        }
                        Ok(()) => speak(&speaker, &turn),
                    };
                    set_state!(if spoken { "speaking" } else { "done" });
                }
            }
        }

        // online assistant: the question goes to taunus-accountsd
        if turn.online && turn.question.is_some() {
            let q = turn.question.take().unwrap();
            turn.answering = true;
            set_state!("answering");
            let (tx, n) = (tx.clone(), turn.n);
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
        // the question is in and the model is up: answer
        if let (true, Some(s)) = (turn.question.is_some(), server.clone()) {
            let q = turn.question.take().unwrap();
            turn.answering = true;
            set_state!("answering");
            let (tx, n, stop) = (tx.clone(), turn.n, turn.stop.clone());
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
        // nothing left to answer: unload our model
        let busy = turn.recording.is_some()
            || turn.transcribing
            || turn.question.is_some()
            || turn.answering;
        if !busy && server.is_some() {
            eprintln!("taunus-voice: unloading the language model");
            server = None;
        }
        // (a model still loading for a question that never came is dropped here once it arrives)

        // speech recognition in memory unless a language model is (and no question is in flight)
        let llm_in_memory = server.is_some() || clients.iter().any(|c| c.llm == "ready");
        let want = turn.recording.is_some() || turn.transcribing || !llm_in_memory;
        if want != stt_wanted {
            stt_wanted = want;
            eprintln!(
                "taunus-voice: {} speech recognition",
                if want { "loading" } else { "unloading" }
            );
            let _ = stt.send(if want { SttCmd::Load } else { SttCmd::Unload });
        }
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
