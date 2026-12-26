//! The language model: llama.cpp's `llama-server` as a child process on a loopback port, and a small
//! HTTP client for its OpenAI-style streaming chat endpoint.
//!
//! The server runs only while its owner runs (Chat, or the voice daemon while it answers) and dies
//! with it (PR_SET_PDEATHSIG), so the model's RAM is free again afterwards. It keeps the processed prompt between requests, so a new message
//! only costs its own tokens, not the whole conversation again.
pub mod text;
mod tools;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A model Chat can download and run.
pub struct Model {
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    /// bytes, for the download progress
    pub size: u64,
    /// extra request fields this model needs (e.g. Qwen3: answer without a thinking phase)
    pub extra: &'static str,
}

/// Best first. The default is the first one that is installed (or the first one, to download).
/// Short on purpose: every token of it is processed before the first answer (slowly, on this CPU).
const SYSTEM: &str =
    "You are the assistant on Taunus, a small smart display. Answer briefly and plainly, \
like in a conversation; no tables. If you do not know something, say so.";

/// The system prompt with today's date (the model knows nothing about "now" otherwise). Chat and
/// voice use the same one, so they share the saved prompt state.
pub fn system_prompt() -> String {
    let date = Command::new("date")
        .arg("+%A, %d %B %Y")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if date.is_empty() {
        SYSTEM.to_string()
    } else {
        format!("{SYSTEM} Today is {date}.")
    }
}

/// Start the server for `model` and make it ready to answer: the processed system prompt comes from
/// the saved state (`restore`) when there is one, and is saved for next time.
pub fn start_ready(model: &Model, who: &str) -> Result<Server, String> {
    let t = Instant::now();
    let mut s = Server::start(&models_dir().join(model.file))?;
    s.tools = tools::skills();
    eprintln!("{who}: {} loaded in {} ms", model.name, t.elapsed().as_millis());
    // per model: the state only fits the model that made it
    let slot = format!("{}.bin", model.file);
    let restored = s.restore(&slot);
    match s.warm(&system_prompt(), model.extra) {
        Ok(()) => {
            if let Err(e) = s.save(&slot) {
                eprintln!("{who}: saving the prompt state: {e}");
            }
        }
        Err(e) => eprintln!("{who}: warm-up: {e}"),
    }
    eprintln!(
        "{who}: ready after {} ms (prompt state {})",
        t.elapsed().as_millis(),
        if restored { "restored" } else { "computed" }
    );
    Ok(s)
}

pub const MODELS: &[Model] = &[Model {
    name: "Qwen3 1.7B",
    file: "Qwen3-1.7B-Q4_K_M.gguf",
    url: "https://huggingface.co/unsloth/Qwen3-1.7B-GGUF/resolve/main/Qwen3-1.7B-Q4_K_M.gguf",
    size: 1_107_409_472,
    extra: r#""chat_template_kwargs":{"enable_thinking":false}"#,
}];

/// Ask the kernel to read the installed model into the page cache (non-blocking readahead): a cold
/// start otherwise spends ~6 s reading 1.1 GB from flash.
pub fn prefetch() {
    use std::os::fd::AsRawFd;
    let Some(m) = installed() else { return };
    if let Ok(f) = std::fs::File::open(models_dir().join(m.file)) {
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        // WILLNEED starts readahead of the whole range and returns; read() it too so it is done
        // before we exit (the readahead would continue anyway, but this makes it measurable)
        unsafe {
            libc::posix_fadvise(f.as_raw_fd(), 0, len as libc::off_t, libc::POSIX_FADV_WILLNEED)
        };
        let mut buf = vec![0u8; 1 << 20];
        let mut r = std::io::BufReader::new(f);
        while matches!(std::io::Read::read(&mut r, &mut buf), Ok(n) if n > 0) {}
    }
}

/// Saved prompt states (see [`Server::restore`]).
pub fn slot_dir() -> PathBuf {
    taunus_core::paths::cache_dir().join("chat-slots")
}

pub fn models_dir() -> PathBuf {
    taunus_core::paths::data_dir().join("models")
}

/// The model to use: the first of [`MODELS`] that is on disk.
pub fn installed() -> Option<&'static Model> {
    MODELS.iter().find(|m| models_dir().join(m.file).is_file())
}

pub struct Server {
    child: Child,
    port: u16,
    /// sent with every request: web pages can reach a loopback port too
    key: String,
    /// the skills' tools (OpenAI form), the same in every request so the processed prompt is reused (tools.rs)
    tools: Vec<serde_json::Value>,
}

/// A fresh API key for this server, in a file only we can read (not on the command line: /proc shows that to all).
fn new_key() -> Result<(String, std::path::PathBuf), String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let mut b = [0u8; 24];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| format!("random: {e}"))?;
    let key: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let path = taunus_core::paths::runtime_dir().join("taunus-chat-llama.key");
    let _ = std::fs::remove_file(&path);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut f| f.write_all(key.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((key, path))
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Start `cmd` from a thread that lives as long as Chat: PR_SET_PDEATHSIG fires when the *thread*
/// that forked the child ends, so a short-lived worker would take the server down with it.
fn spawn_owned(cmd: Command) -> std::io::Result<Child> {
    use std::sync::mpsc::{channel, Sender};
    type Job = (Command, Sender<std::io::Result<Child>>);
    static SPAWNER: Mutex<Option<Sender<Job>>> = Mutex::new(None);
    let mut s = SPAWNER.lock().unwrap();
    let tx = s.get_or_insert_with(|| {
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new()
            .name("taunus-chat-spawner".into())
            .spawn(move || {
                for (mut cmd, back) in rx {
                    let _ = back.send(cmd.spawn());
                }
            })
            .expect("spawner thread");
        tx
    });
    let (back, result) = channel();
    tx.send((cmd, back)).map_err(|_| std::io::Error::other("spawner gone"))?;
    result.recv().map_err(|_| std::io::Error::other("spawner gone"))?
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// Threads for generation: the four big cores (Cortex-A73 on the MT8183). More threads put work on the
/// little cores and slow everything down to their pace.
const THREADS: &str = "4";
const BIG_CORES: &str = "4-7";
/// Context window in tokens. RAM grows with it: Qwen3 1.7B's KV cache at 4096 (f16) is ~470 MB and
/// pushes the server to 1.4 GB, which makes the model pages thrash (0.2 tokens/s); 2048 with an
/// 8-bit cache is ~120 MB.
pub const CONTEXT: usize = 2048;
/// Longest a warm-up may take (a full context read at ~4 tokens/s is about 9 minutes).
const WARM_MAX: Duration = Duration::from_secs(600);

impl Server {
    /// Start `llama-server` for `model` and wait until it has loaded it.
    pub fn start(model: &Path) -> Result<Server, String> {
        let port = free_port().map_err(|e| format!("no free port: {e}"))?;
        let (key, key_file) = new_key()?;
        let log = taunus_core::paths::runtime_dir().join("taunus-chat-llama.log");
        let log = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
        // big cores only (measured: the little ones slow everything down to their pace)
        let mut cmd = Command::new("taskset");
        cmd.args(["-c", BIG_CORES, "llama-server", "-m"]).arg(model).args([
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "-c",
            &CONTEXT.to_string(),
            "-t",
            THREADS,
            "--jinja",
            "--no-webui",
            "--api-key-file",
            key_file.to_str().ok_or("runtime dir is not UTF-8")?,
            "--parallel",
            "1",
            "-fa",
            "on",
            "-ctk",
            "q8_0",
            "-ctv",
            "q8_0",
            // measured (device, warm page cache): 4.1 s -> 2.2 s to "listening". -fit projects memory use
            // (~1 s; the context is fixed here anyway), the warm-up run only touches the weights
            "-fit",
            "off",
            "--no-warmup",
            // prompts are kept by the slot save/restore files, not in a RAM cache (default limit 8 GB)
            "--cache-ram",
            "0",
            "--slot-save-path",
        ]);
        let slots = slot_dir();
        let _ = std::fs::create_dir_all(&slots);
        cmd.arg(&slots);
        cmd.stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
        // dies with Chat, whatever way Chat ends
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let child = spawn_owned(cmd).map_err(|e| format!("llama-server: {e}"))?;
        let mut server = Server { child, port, key, tools: Vec::new() };
        let end = Instant::now() + Duration::from_secs(120);
        while Instant::now() < end {
            if let Ok(Some(status)) = server.child.try_wait() {
                return Err(format!(
                    "llama-server stopped ({status}); see $XDG_RUNTIME_DIR/taunus-chat-llama.log"
                ));
            }
            if matches!(server.get("/health"), Ok(200)) {
                return Ok(server);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let _ = server.child.kill();
        Err("the model did not load within two minutes".into())
    }

    fn connect(&self) -> std::io::Result<TcpStream> {
        TcpStream::connect(("127.0.0.1", self.port))
    }

    /// Status code of a GET.
    fn get(&self, path: &str) -> std::io::Result<u16> {
        let mut s = self.connect()?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n", self.key)?;
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line)?;
        Ok(status_code(&line).unwrap_or(0))
    }

    /// POST a JSON body; status code and response body.
    fn post(&self, path: &str, body: &str) -> std::io::Result<(u16, String)> {
        let mut s = self.connect()?;
        s.set_read_timeout(Some(Duration::from_secs(60)))?;
        write!(s, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", self.key, body.len())?;
        let mut resp = String::new();
        s.read_to_string(&mut resp)?;
        let code = status_code(resp.lines().next().unwrap_or("")).unwrap_or(0);
        let body = resp.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
        Ok((code, body))
    }

    /// Load the processed prompt saved by [`save`](Self::save) (a few MB) instead of reading the
    /// system prompt again (~16 s). A later request that starts the same way reuses it; a changed
    /// tail (the date in the system prompt) is all that is read again.
    pub fn restore(&self, name: &str) -> bool {
        matches!(
            self.post(
                "/slots/0?action=restore",
                &serde_json::json!({ "filename": name }).to_string()
            ),
            Ok((200, _))
        )
    }

    pub fn save(&self, name: &str) -> Result<(), String> {
        match self
            .post("/slots/0?action=save", &serde_json::json!({ "filename": name }).to_string())
        {
            Ok((200, _)) => Ok(()),
            Ok((code, body)) => Err(error_text(code, &body)),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Process `system` once so it sits in the server's prompt cache: later requests that start with it
    /// only pay for their new tokens (reading is slow here, ~4 tokens/s for Qwen3 1.7B).
    pub fn warm(&self, system: &str, extra: &str) -> Result<(), String> {
        let msgs = [
            serde_json::json!({"role": "system", "content": tools::system(system, &self.tools)}),
            serde_json::json!({"role": "user", "content": "Hi"}),
        ];
        let extra = if extra.is_empty() {
            r#""max_tokens":1"#.to_string()
        } else {
            format!(r#"{extra},"max_tokens":1"#)
        };
        // a wedged server must not hold Chat's start forever (reading a long prompt takes minutes here)
        let deadline = Instant::now() + WARM_MAX;
        self.chat_until(
            &msgs,
            &extra,
            &Arc::new(AtomicBool::new(false)),
            Some(deadline),
            &mut |_| {},
        )
        .map(|_| ())
    }

    /// Send the conversation; `on_text` gets the answer piece by piece. With skills, the model may call their tools
    /// first (tools.rs); `on_tool` hears of each call (name, input, None) and its result (…, Some(text), "error: …" when it failed). Returns the generation speed (tokens/s) when the server reported it. `stop` ends the
    /// answer early (it closes the connection, which makes the server stop generating).
    pub fn chat(
        &self,
        messages: &[(String, String)],
        extra: &str,
        stop: &Arc<AtomicBool>,
        mut on_text: impl FnMut(&str),
        mut on_tool: impl FnMut(&str, &serde_json::Value, Option<&str>),
    ) -> Result<Option<f64>, String> {
        let mut msgs = tools::history(messages);
        if let Some(m) = msgs.first_mut().filter(|m| m["role"] == "system") {
            m["content"] = tools::system(m["content"].as_str().unwrap_or(""), &self.tools).into();
        }
        tools::run(self, &mut msgs, extra, stop, &mut on_text, &mut on_tool)
    }

    /// One request: the text goes to `on_text`, the tool calls it asked for come back.
    fn chat_until(
        &self,
        msgs: &[serde_json::Value],
        extra: &str,
        stop: &Arc<AtomicBool>,
        deadline: Option<Instant>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Turn, String> {
        let mut req = serde_json::json!({ "messages": msgs, "stream": true, "cache_prompt": true, "temperature": 0.7, "top_p": 0.8, "top_k": 20 });
        if !self.tools.is_empty() {
            req["tools"] = self.tools.clone().into();
        }
        let mut body = req.to_string();
        if !extra.is_empty() {
            body.pop();
            body.push(',');
            body.push_str(extra);
            body.push('}');
        }
        let mut s = self.connect().map_err(|e| format!("model server: {e}"))?;
        let req = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.key,
            body.len()
        );
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        // checks `stop` between reads
        s.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
        let closer = s.try_clone().map_err(|e| e.to_string())?;
        let mut r = BufReader::new(Interruptible { s, stop: stop.clone(), deadline });

        let mut status = String::new();
        r.read_line(&mut status).map_err(|e| e.to_string())?;
        let code = status_code(&status).unwrap_or(0);
        let mut chunked = false;
        loop {
            let mut h = String::new();
            if r.read_line(&mut h).map_err(|e| e.to_string())? == 0 || h == "\r\n" {
                break;
            }
            let h = h.to_ascii_lowercase();
            if h.starts_with("transfer-encoding:") && h.contains("chunked") {
                chunked = true;
            }
        }
        let mut body: Box<dyn BufRead> = if chunked {
            Box::new(BufReader::new(Dechunk { r, left: 0, done: false }))
        } else {
            Box::new(r)
        };
        if code != 200 {
            let mut text = String::new();
            let _ = body.read_to_string(&mut text);
            return Err(error_text(code, &text));
        }
        let mut turn = Turn::default();
        let mut line = String::new();
        loop {
            line.clear();
            match body.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e)
                    if e.kind() == std::io::ErrorKind::ConnectionAborted
                        && stop.load(Ordering::Relaxed) =>
                {
                    break
                } // stopped
                Err(e) => return Err(e.to_string()),
            }
            let Some(data) = line.trim_end().strip_prefix("data: ") else { continue };
            if data == "[DONE]" {
                break;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(data) else { continue };
            if let Some(t) = v.pointer("/choices/0/delta/content").and_then(|c| c.as_str()) {
                on_text(t);
                turn.text.push_str(t);
            }
            if let Some(calls) = v.pointer("/choices/0/delta/tool_calls").and_then(|c| c.as_array())
            {
                tools::assemble(&mut turn.calls, calls);
            }
            if let Some(tps) = v.pointer("/timings/predicted_per_second").and_then(|t| t.as_f64()) {
                turn.speed = Some(tps);
            }
            if let Some(e) = v.get("error") {
                return Err(e
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("error")
                    .to_string());
            }
        }
        let _ = closer.shutdown(Shutdown::Both);
        Ok(turn)
    }
}

/// What one request gave.
#[derive(Default)]
struct Turn {
    text: String,
    calls: Vec<tools::Call>,
    speed: Option<f64>,
}

fn status_code(line: &str) -> Option<u16> {
    line.split_whitespace().nth(1)?.parse().ok()
}

fn error_text(code: u16, body: &str) -> String {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(String::from))
        .unwrap_or_else(|| format!("model server answered {code}"))
}

/// A socket read that gives up (as `ConnectionAborted`; not `Interrupted`, which std's readers retry)
/// once `stop` is set; read timeouts just retry.
struct Interruptible {
    s: TcpStream,
    stop: Arc<AtomicBool>,
    deadline: Option<Instant>,
}

impl Read for Interruptible {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(std::io::ErrorKind::ConnectionAborted.into());
            }
            if self.deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the model server did not answer in time",
                ));
            }
            match self.s.read(buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue
                }
                r => return r,
            }
        }
    }
}

/// HTTP/1.1 chunked transfer encoding -> plain body.
struct Dechunk<R: BufRead> {
    r: R,
    left: usize,
    done: bool,
}

impl<R: BufRead> Read for Dechunk<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.done {
            return Ok(0);
        }
        if self.left == 0 {
            let mut size = String::new();
            // a chunk ends with CRLF before the next size line
            while size.trim().is_empty() {
                size.clear();
                if self.r.read_line(&mut size)? == 0 {
                    self.done = true;
                    return Ok(0);
                }
            }
            let hex = size.trim().split(';').next().unwrap_or("0");
            self.left = usize::from_str_radix(hex, 16).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "bad chunk size")
            })?;
            if self.left == 0 {
                self.done = true;
                return Ok(0);
            }
        }
        let n = buf.len().min(self.left);
        let got = self.r.read(&mut buf[..n])?;
        if got == 0 {
            self.done = true;
        }
        self.left -= got;
        Ok(got)
    }
}

/// Download `m` into the models folder (resumes a partial download). `progress` gets 0..1.
/// Uses wget (busybox has it, with TLS through ssl_client).
pub fn download(
    m: &Model,
    stop: &Arc<AtomicBool>,
    mut progress: impl FnMut(f32),
) -> Result<(), String> {
    let dir = models_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let part = dir.join(format!("{}.part", m.file));
    let mut child = Command::new("wget")
        .args(["-q", "-c", "-O"])
        .arg(&part)
        .arg(m.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("wget: {e}"))?;
    loop {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
        let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        progress((have as f32 / m.size as f32).min(1.0));
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let mut err = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = e.read_to_string(&mut err);
            }
            let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if !status.success() || have != m.size {
                return Err(if err.trim().is_empty() {
                    format!("download failed ({have} of {} bytes)", m.size)
                } else {
                    err.trim().to_string()
                });
            }
            std::fs::rename(&part, dir.join(m.file)).map_err(|e| e.to_string())?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dechunk() {
        let raw = b"5\r\nhello\r\n7;ext=1\r\n, world\r\n0\r\n\r\n";
        let mut d = Dechunk { r: BufReader::new(&raw[..]), left: 0, done: false };
        let mut out = String::new();
        d.read_to_string(&mut out).unwrap();
        assert_eq!(out, "hello, world");
    }

    #[test]
    fn status_and_errors() {
        assert_eq!(status_code("HTTP/1.1 503 Service Unavailable\r\n"), Some(503));
        assert_eq!(
            error_text(400, r#"{"error":{"code":400,"message":"context full"}}"#),
            "context full"
        );
        assert_eq!(error_text(500, "garbage"), "model server answered 500");
    }
}
