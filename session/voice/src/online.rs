//! The online assistant (Claude, Ollama, Home Assistant) through taunus-accountsd.
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// taunus-accountsd has an assistant (Claude, Ollama, Home Assistant) that Settings allows; else
/// the model here.
pub fn online_assistant() -> bool {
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
pub fn ask_online(q: &str) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    let path = taunus_core::paths::runtime_dir().join("taunus-accountsd.sock");
    let mut s =
        UnixStream::connect(path).map_err(|_| taunus_i18n::t!("voice.accounts-not-running"))?;
    s.set_read_timeout(Some(Duration::from_secs(150))).ok();
    s.write_all(format!("{}\n", serde_json::json!({"ask": q, "rid": 7})).as_bytes())
        .map_err(|e| e.to_string())?;
    for line in BufReader::new(s).lines() {
        let line = line.map_err(|_| taunus_i18n::t!("voice.no-answer"))?;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if v["reply"] != 7 {
            continue;
        }
        if let Some(a) = v["answer"].as_str() {
            return Ok(a.to_string());
        }
        return Err(v["error"]
            .as_str()
            .map_or_else(|| taunus_i18n::t!("voice.assistant-failed"), str::to_string));
    }
    Err(taunus_i18n::t!("voice.no-answer"))
}
