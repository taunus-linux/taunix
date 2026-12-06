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
//! `{"voice":"listening"|"transcribing"|"thinking"|"answering"|"done"|"idle"}`, `{"heard":"..."}`,
//! `{"answer":"<the answer so far, plain text>"}`, `{"error":"..."}`.
//! From clients: `{"llm":"loading"|"ready"}` (Chat), `{"cancel":true}` (shell: panel dismissed or
//! the device is locked), and for tests `{"feed":"/path/16k-s16le-mono.raw"}`: that audio goes into the
//! pipeline in place of the microphones (`taunus-voice --feed FILE` sends it).
taunus_i18n::load!();
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use taunus_llm as llm;

mod endpoint;
mod stt;
mod wake;

use endpoint::{Endpoint, Floor, Verdict};

const WAKE_DIR: &str = "/usr/share/taunus/voice";
const WAKE_MODEL: &str = "hey_jarvis_v0.1.onnx";
const THRESHOLD: f32 = 0.5;
const STT_MODEL: &str = "ggml-base.en-q5_1.bin";
const STT_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en-q5_1.bin";
const STT_LANG: &str = "en";
const STT_THREADS: usize = 4;
const LITTLE_CORES: &[usize] = &[0, 1, 2, 3];
const BIG_CORES: &[usize] = &[4, 5, 6, 7];

enum Ev {
    Audio(Vec<i16>),
    Client(UnixStream),
    Msg(u64, serde_json::Value),
    Gone(u64),
    SttLoaded(Result<(), String>),
    Text(Result<String, String>),
    LlmReady(Result<llm::Server, String>),
    Answer(u64, String),
    AnswerDone(u64, Result<(), String>),
    /// the online assistant could not answer (offline, refused key): (turn, question, why)
    OnlineFailed(u64, String, String),
}

enum SttCmd {
    Load,
    Unload,
    Run(Vec<f32>),
}

pub fn socket_path() -> PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-voice.sock")
}

fn stt_model() -> PathBuf {
    taunus_core::paths::data_dir().join("models").join(STT_MODEL)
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
}

/// taunus-accountsd has an assistant (Claude, Ollama, Home Assistant) that Settings allows; else the model here.
fn online_assistant() -> bool {
    use std::io::{BufRead, BufReader, Write};
    let path = taunus_core::paths::runtime_dir().join("taunus-accountsd.sock");
    let Ok(mut s) = UnixStream::connect(path) else { return false };
    s.set_read_timeout(Some(Duration::from_secs(3))).ok();
    if s.write_all(b"{\"state\":true,\"rid\":5}\n").is_err() {
        return false;
    }
    BufReader::new(s)
        .lines()
        .map_while(Result::ok)
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(&l).ok())
        .find(|v| v["reply"] == 5)
        .is_some_and(|v| v["assistant"].as_str().is_some_and(|a| !a.is_empty()))
}

/// Asks taunus-accountsd; blocks until the answer (or an error) is in.
fn ask_online(q: &str) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    let path = taunus_core::paths::runtime_dir().join("taunus-accountsd.sock");
    let mut s = UnixStream::connect(path).map_err(|_| taunus_i18n::t!("voice.accounts-not-running"))?;
    s.set_read_timeout(Some(Duration::from_secs(150))).ok();
    s.write_all(format!("{}\n", serde_json::json!({"ask": q, "rid": 7})).as_bytes()).map_err(|e| e.to_string())?;
    for line in BufReader::new(s).lines() {
        let line = line.map_err(|_| taunus_i18n::t!("voice.no-answer"))?;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if v["reply"] != 7 {
            continue;
        }
        if let Some(a) = v["answer"].as_str() {
            return Ok(a.to_string());
        }
        return Err(v["error"].as_str().map_or_else(|| taunus_i18n::t!("voice.assistant-failed"), str::to_string));
    }
    Err(taunus_i18n::t!("voice.no-answer"))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--feed") {
        let path = std::fs::canonicalize(args.get(2).map(String::as_str).unwrap_or("")).unwrap_or_else(|e| {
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
    let wake_dir = std::env::var_os("TAUNUS_VOICE_WAKE_DIR").map(PathBuf::from).unwrap_or_else(|| WAKE_DIR.into());
    let mut wake = match wake::Wake::load(&wake_dir, WAKE_MODEL) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("taunus-voice: wake word model: {e}");
            std::process::exit(1);
        }
    };
    let stt = spawn_stt(tx.clone());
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
                    match ep.frame(db, floor.0) {
                        Verdict::Continue => {}
                        Verdict::Nothing => {
                            eprintln!("taunus-voice: nothing said");
                            turn.recording = None;
                            set_state!("idle");
                            wake.reset();
                        }
                        Verdict::Done => {
                            let (buf, _) = turn.recording.take().unwrap();
                            eprintln!("taunus-voice: question of {:.1} s", buf.len() as f32 / 16000.0);
                            turn.transcribing = true;
                            set_state!("transcribing");
                            let _ = stt.send(SttCmd::Run(buf.iter().map(|&s| s as f32 / 32768.0).collect()));
                        }
                    }
                } else if !turn.transcribing {
                    floor.update(db);
                    match wake.step(&pcm) {
                        Ok(Some(score)) => {
                            best = best.max(score);
                            if score >= THRESHOLD {
                                eprintln!("taunus-voice: wake word ({score:.2}), floor {:.0} dB", floor.0);
                                wake.reset();
                                // a new question replaces one still being answered
                                turn.stop.store(true, Ordering::Relaxed);
                                turns += 1;
                                let online = online_assistant();
                                turn = Turn { n: turns, recording: Some((Vec::new(), Endpoint::default())), online, ..Default::default() };
                                set_state!("listening");
                                if !online && server.is_none() && llm_loading.is_none() {
                                    if let Some(m) = llm::installed() {
                                        llm_loading = Some(turns);
                                        let tx = tx.clone();
                                        std::thread::spawn(move || {
                                            let _ = tx.send(Ev::LlmReady(llm::start_ready(m, "taunus-voice")));
                                        });
                                    }
                                }
                            }
                        }
                        Ok(None) => {}
                        Err(e) => eprintln!("taunus-voice: wake word: {e}"),
                    }
                    if debug && last_log.elapsed() > Duration::from_secs(2) {
                        eprintln!("taunus-voice: level {db:.0} dB, floor {:.0} dB, best score {best:.3}", floor.0);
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
                if let Some(l) = v["llm"].as_str() {
                    if let Some(c) = clients.iter_mut().find(|c| c.id == id) {
                        c.llm = l.to_string();
                    }
                }
                if let Some(f) = v["feed"].as_str() {
                    match std::fs::read(f) {
                        Ok(b) => feed.extend(b.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]))),
                        Err(e) => eprintln!("taunus-voice: feed {f}: {e}"),
                    }
                }
                if v["cancel"].as_bool() == Some(true) && state != "idle" && state != "done" {
                    eprintln!("taunus-voice: cancelled");
                    turn.stop.store(true, Ordering::Relaxed);
                    turns += 1;
                    turn = Turn { n: turns, ..Default::default() };
                    server = None;
                    set_state!("idle");
                    wake.reset();
                }
            }
            Ev::Gone(id) => clients.retain(|c| c.id != id),
            Ev::SttLoaded(r) => {
                if let Err(e) = r {
                    eprintln!("taunus-voice: speech recognition: {e}");
                }
            }
            Ev::Text(r) => {
                turn.transcribing = false;
                wake.reset();
                match r.map(|t| stt::clean(&t)) {
                    Ok(text) if !text.is_empty() => {
                        eprintln!("taunus-voice: heard {text:?}");
                        send(&mut clients, serde_json::json!({ "heard": text }));
                        if !turn.online && server.is_none() && llm_loading.is_none() && llm::installed().is_none() {
                            send(&mut clients, serde_json::json!({ "error": taunus_i18n::t!("voice.no-model") }));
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
                            send(&mut clients, serde_json::json!({ "error": taunus_i18n::t!("voice.model-not-started", e) }));
                            turn.question = None;
                            set_state!("idle");
                        }
                    }
                }
            }
            Ev::Answer(n, text) => {
                if n == turn.n {
                    send(&mut clients, serde_json::json!({ "answer": llm::text::display(&text) }));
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
                                    let _ = tx.send(Ev::LlmReady(llm::start_ready(m, "taunus-voice")));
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
                    if let Err(e) = r {
                        send(&mut clients, serde_json::json!({ "error": e }));
                    }
                    // TODO: speech output; the model goes once the answer has been spoken
                    set_state!("done");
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
        let busy = turn.recording.is_some() || turn.transcribing || turn.question.is_some() || turn.answering;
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
            eprintln!("taunus-voice: {} speech recognition", if want { "loading" } else { "unloading" });
            let _ = stt.send(if want { SttCmd::Load } else { SttCmd::Unload });
        }
    }
}

/// The speech recognition model lives on its own thread (big cores while it transcribes).
fn spawn_stt(tx: Sender<Ev>) -> Sender<SttCmd> {
    let (ctx, crx) = channel::<SttCmd>();
    std::thread::spawn(move || {
        let mut model: Option<stt::Stt> = None;
        let load = |model: &mut Option<stt::Stt>| -> Result<(), String> {
            if model.is_none() {
                let path = stt_model();
                if !path.exists() {
                    download_stt_model()?;
                }
                let t = Instant::now();
                *model = Some(stt::Stt::load(&path)?);
                eprintln!("taunus-voice: speech recognition loaded in {} ms", t.elapsed().as_millis());
            }
            Ok(())
        };
        for cmd in crx {
            match cmd {
                SttCmd::Load => {
                    let r = load(&mut model);
                    let _ = tx.send(Ev::SttLoaded(r));
                }
                SttCmd::Unload => model = None,
                SttCmd::Run(pcm) => {
                    let r = load(&mut model).and_then(|()| {
                        pin(BIG_CORES);
                        let t = Instant::now();
                        let r = model.as_mut().unwrap().run(&pcm, STT_THREADS, STT_LANG);
                        eprintln!("taunus-voice: transcribed {:.1} s of audio in {} ms", pcm.len() as f32 / 16000.0, t.elapsed().as_millis());
                        pin(LITTLE_CORES);
                        r
                    });
                    let _ = tx.send(Ev::Text(r));
                }
            }
        }
    });
    ctx
}

fn download_stt_model() -> Result<(), String> {
    let path = stt_model();
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    let part = path.with_extension("part");
    eprintln!("taunus-voice: downloading {STT_MODEL}");
    let ok = Command::new("wget").args(["-q", "-c", "-O"]).arg(&part).arg(STT_URL).status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        return Err("could not download the speech recognition model".into());
    }
    std::fs::rename(&part, &path).map_err(|e| e.to_string())
}

/// 16 kHz mono s16 from PipeWire in 80 ms chunks; pw-record is restarted if it ends.
fn spawn_mic(tx: Sender<Ev>) {
    std::thread::spawn(move || loop {
        let child = Command::new("pw-record")
            .args(["--rate", "16000", "--channels", "1", "--format", "s16", "--raw", "-"])
            .env("PIPEWIRE_PROPS", "{ media.role = Communication node.name = taunus-voice }")
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        match child {
            Ok(mut c) => {
                let mut out = c.stdout.take().unwrap();
                let mut buf = vec![0u8; wake::STEP * 2];
                while out.read_exact(&mut buf).is_ok() {
                    let pcm = buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                    if tx.send(Ev::Audio(pcm)).is_err() {
                        let _ = c.kill();
                        return;
                    }
                }
                let _ = c.kill();
                let _ = c.wait();
                eprintln!("taunus-voice: microphone stream ended, restarting");
            }
            Err(e) => eprintln!("taunus-voice: pw-record: {e}"),
        }
        std::thread::sleep(Duration::from_secs(2));
    });
}

fn spawn_server(tx: Sender<Ev>) {
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let l = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-voice: {}: {e}", path.display());
            std::process::exit(1);
        }
    };
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            // a client that stops reading is dropped (its write fails) instead of stopping us
            let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(500)));
            if tx.send(Ev::Client(s)).is_err() {
                break;
            }
        }
    });
}
