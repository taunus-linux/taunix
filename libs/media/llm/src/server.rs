//! The `llama-server` child process: starting it, its key, and the saved prompt states.
use crate::http::{error_text, get_request, post_request, status_code};
use crate::models::{models_dir, Model};
use crate::prompt::system_prompt;
use crate::tools;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Threads for generation: the four big cores (Cortex-A73 on the MT8183). More threads put work
/// on the little cores and slow everything down to their pace.
const THREADS: &str = "4";
const BIG_CORES: &str = "4-7";
/// Context window in tokens. RAM grows with it: Qwen3 1.7B's KV cache at 4096 (f16) is ~470 MB and
/// pushes the server to 1.4 GB, which makes the model pages thrash (0.2 tokens/s); 2048 with an
/// 8-bit cache is ~120 MB.
pub const CONTEXT: usize = 2048;

pub struct Server {
    child: Child,
    port: u16,
    /// sent with every request: web pages can reach a loopback port too
    pub(crate) key: String,
    /// the skills' tools (OpenAI form), the same in every request so the processed prompt is
    /// reused (tools.rs)
    pub(crate) tools: Vec<serde_json::Value>,
}

/// A fresh API key for this server, in a file only we can read (not on the command line: /proc
/// shows that to all).
fn new_key() -> Result<(String, PathBuf), String> {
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

/// The server's command line; its output goes to a log in the runtime dir.
fn command(model: &Path, port: u16, key_file: &Path) -> Result<Command, String> {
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
        // measured (device, warm page cache): 4.1 s -> 2.2 s to "listening". -fit projects memory
        // use (~1 s; the context is fixed here anyway), the warm-up run only touches the weights
        "-fit",
        "off",
        "--no-warmup",
        // prompts are kept by the slot save/restore files, not in a RAM cache (default limit 8 GB)
        "--cache-ram",
        "0",
        "--slot-save-path",
    ]);
    let slots = slot_dir();
    if let Err(e) = std::fs::create_dir_all(&slots) {
        // the server still answers, only the prompt state is not kept
        eprintln!("llama-server: {}: {e}", slots.display());
    }
    cmd.arg(&slots);
    cmd.stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
    // dies with Chat, whatever way Chat ends
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    Ok(cmd)
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// Saved prompt states (see [`Server::restore`]).
pub fn slot_dir() -> PathBuf {
    taunus_core::paths::cache_dir().join("chat-slots")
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

impl Server {
    /// Start `llama-server` for `model` and wait until it has loaded it.
    pub fn start(model: &Path) -> Result<Server, String> {
        let port = free_port().map_err(|e| format!("no free port: {e}"))?;
        let (key, key_file) = new_key()?;
        let cmd = command(model, port, &key_file)?;
        let child = spawn_owned(cmd).map_err(|e| format!("llama-server: {e}"))?;
        let mut server = Server { child, port, key, tools: Vec::new() };
        server.wait_loaded()?;
        Ok(server)
    }

    fn wait_loaded(&mut self) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(120);
        while Instant::now() < end {
            if let Ok(Some(status)) = self.child.try_wait() {
                return Err(format!(
                    "llama-server stopped ({status}); see $XDG_RUNTIME_DIR/taunus-chat-llama.log"
                ));
            }
            if matches!(self.get("/health"), Ok(200)) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        let _ = self.child.kill();
        Err("the model did not load within two minutes".into())
    }

    pub(crate) fn connect(&self) -> std::io::Result<TcpStream> {
        TcpStream::connect(("127.0.0.1", self.port))
    }

    /// Status code of a GET.
    fn get(&self, path: &str) -> std::io::Result<u16> {
        let mut s = self.connect()?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        s.write_all(get_request(path, &self.key).as_bytes())?;
        let mut line = String::new();
        BufReader::new(s).read_line(&mut line)?;
        Ok(status_code(&line).unwrap_or(0))
    }

    /// POST a JSON body; status code and response body.
    fn post(&self, path: &str, body: &str) -> std::io::Result<(u16, String)> {
        let mut s = self.connect()?;
        s.set_read_timeout(Some(Duration::from_secs(60)))?;
        s.write_all(post_request(path, &self.key, body).as_bytes())?;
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
}
