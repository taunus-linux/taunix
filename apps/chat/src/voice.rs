//! Tell taunus-voice (wake word / speech recognition daemon) when our language model is in memory:
//! it unloads speech recognition meanwhile and loads it again once we are gone (the connection
//! closes with us). Protocol in session/voice/src/main.rs.
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::Mutex;
use std::time::Duration;

static CONN: Mutex<Option<UnixStream>> = Mutex::new(None);

fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-voice.sock")
}

/// "loading" | "ready" (model in memory)
pub fn report(state: &'static str) {
    std::thread::spawn(move || {
        let line = format!("{}\n", serde_json::json!({ "llm": state }));
        for _ in 0..5 {
            let mut c = CONN.lock().unwrap();
            if c.is_none() {
                *c = UnixStream::connect(socket()).ok();
            }
            if let Some(s) = c.as_mut() {
                if s.write_all(line.as_bytes()).is_ok() {
                    return; // kept open: the daemon sees us go when it closes
                }
                *c = None;
            }
            drop(c);
            std::thread::sleep(Duration::from_secs(2));
        }
        eprintln!("taunus-chat: taunus-voice not reached, it was not told: {state}");
    });
}
