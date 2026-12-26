//! taunus-voice: the session's voice assistant (started by labwc autostart, runs as the user).
//!
//! * listens to the microphones all the time (PipeWire's default source, 16 kHz mono via
//!   pw-record) for the wake word ("Hey Jarvis", see `wake`), on the little cores;
//! * after the wake word: starts the language model (`taunus_llm`) while the user is still
//!   speaking, records the question until the user stops (`endpoint`), transcribes it (`stt`) and
//!   answers it. The shell shows all of this in its voice panel on the home screen (it goes home
//!   and ends the apps when it hears the wake word, so the model has the memory).
//!
//! Memory: the speech recognition model stays loaded, except while a language model is in memory:
//! ours (from "ready" until the answer is done; later: until it has been spoken) or Chat's (Chat
//! reports `{"llm":"ready"}` and stays connected; its connection closing means its model is gone).
//! A question that is being recorded or transcribed keeps speech recognition until it is through.
//!
//! Socket $XDG_RUNTIME_DIR/taunus-voice.sock, one JSON object per line, sent to every client:
//! `{"voice":"listening"|"transcribing"|"thinking"|"answering"|"speaking"|"done"|"idle"}`,
//! `{"heard":"..."}`, `{"answer":"<the answer so far, plain text>"}`, `{"error":"..."}`.
//! From clients: `{"llm":"loading"|"ready"}` (Chat), `{"cancel":true}` (shell: panel dismissed or
//! the device is locked), `{"quiet":true}` (stop reading the answer out; see `tts`), and for tests
//! `{"feed":"/path/16k-s16le-mono.raw"}`: that audio goes into the pipeline in place of the
//! microphones (`taunus-voice --feed FILE` sends it). Speech recognition languages (Settings): see
//! `speech`.
taunus_i18n::load!();
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use taunus_llm as llm;

mod answer;
mod assistant;
mod clients;
mod endpoint;
mod io;
mod listen;
mod online;
mod recognize;
mod requests;
mod speech;
mod stt;
mod tts;
mod wake;

use assistant::Assistant;
use io::{send_feed, spawn_mic, spawn_server};
use recognize::{spawn_stt, SttCmd};

const WAKE_DIR: &str = "/usr/share/taunus/voice";
const WAKE_MODEL: &str = "hey_jarvis_v0.1.onnx";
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

/// `--feed FILE`: asks the running daemon to take its audio from that file.
fn feed_client(file: &str) {
    let path = std::fs::canonicalize(file).unwrap_or_else(|e| {
        eprintln!("taunus-voice --feed FILE: {e}");
        std::process::exit(2)
    });
    let sent = UnixStream::connect(socket_path()).and_then(|mut s| send_feed(&mut s, &path));
    if let Err(e) = sent {
        eprintln!("taunus-voice: {e}");
        std::process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--feed") {
        feed_client(args.get(2).map(String::as_str).unwrap_or(""));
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
    let wake = match wake::Wake::load(&wake_dir, WAKE_MODEL) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("taunus-voice: wake word model: {e}");
            std::process::exit(1);
        }
    };
    let mut assistant = start(tx, wake);
    while let Ok(ev) = rx.recv() {
        assistant.handle(ev);
        assistant.settle();
    }
}

/// Starts the threads that feed the event loop.
fn start(tx: Sender<Ev>, wake: wake::Wake) -> Assistant {
    let stt = spawn_stt(tx.clone());
    let speaker = tts::spawn(tx.clone());
    let mut models = speech::Models::default();
    models.start(&tx);
    spawn_mic(tx.clone());
    spawn_server(tx.clone());
    Assistant::new(tx, stt, speaker, wake, models)
}
