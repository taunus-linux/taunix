//! {title} ({app_id}): a Taunus service. Clients connect to $XDG_RUNTIME_DIR/{socket} and exchange
//! one JSON object per line: requests in, answers and state out.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const SOCKET: &str = "{socket}";

/// What every client sees; one lock for the state and for writing, so lines never mix.
#[derive(Default)]
struct Shared {
    greeted: u64,
    clients: Vec<UnixStream>,
}

fn socket_path() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into())).join(SOCKET)
}

fn main() -> std::io::Result<()> {
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    // only programs of the same user may connect
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    eprintln!("{name}: listening on {}", path.display());
    let shared = Arc::new(Mutex::new(Shared::default()));
    for stream in listener.incoming() {
        let stream = stream?;
        let shared = shared.clone();
        std::thread::spawn(move || {
            if let Err(e) = client(stream, &shared) {
                eprintln!("{name}: a client: {e}");
            }
        });
    }
    Ok(())
}

fn send(mut to: &UnixStream, v: &Value) -> std::io::Result<()> {
    to.write_all(format!("{v}\n").as_bytes())
}

fn state(s: &Shared) -> Value {
    json!({ "state": { "greeted": s.greeted } })
}

fn client(stream: UnixStream, shared: &Mutex<Shared>) -> std::io::Result<()> {
    {
        let mut s = shared.lock().unwrap();
        send(&stream, &state(&s))?;
        s.clients.push(stream.try_clone()?);
    }
    for line in BufReader::new(stream.try_clone()?).lines() {
        let line = line?;
        let mut s = shared.lock().unwrap();
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(req) => answer(&req, &mut s),
            Err(e) => json!({ "error": format!("not JSON: {e}") }),
        };
        send(&stream, &reply)?;
    }
    Ok(())
}

/// One request; changes to the state go to every client.
fn answer(req: &Value, s: &mut Shared) -> Value {
    if let Some(who) = req.get("hello").and_then(Value::as_str) {
        s.greeted += 1;
        let st = state(s);
        // clients that went away are dropped
        s.clients.retain(|c| send(c, &st).is_ok());
        return json!({ "greeting": format!("Hello, {who}!") });
    }
    json!({ "error": "unknown request" })
}
