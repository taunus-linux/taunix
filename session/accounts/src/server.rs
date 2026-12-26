//! The socket: taking clients and reading their request lines.
use crate::{send, Daemon, Ev};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::Sender;
use std::time::Duration;
use taunus_accounts::socket;

/// The daemon's socket; None when another copy runs. Exits when it cannot be made.
pub fn bind() -> Option<UnixListener> {
    let path = socket();
    if UnixStream::connect(&path).is_ok() {
        eprintln!("taunus-accountsd: already running");
        return None;
    }
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(l) => Some(l),
        Err(e) => {
            eprintln!("taunus-accountsd: {}: {e}", path.display());
            std::process::exit(1);
        }
    }
}

/// Hands every new client to the main loop.
pub fn accept(listener: UnixListener, tx: Sender<Ev>) {
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            // a client that stops reading is dropped (its write fails) instead of stopping us
            let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
            if tx.send(Ev::Client(s)).is_err() {
                break;
            }
        }
    });
}

fn read_requests(r: UnixStream, cid: u64, tx: Sender<Ev>) {
    for line in BufReader::new(r).lines().map_while(Result::ok) {
        match serde_json::from_str::<Value>(&line) {
            Ok(v) => {
                if tx.send(Ev::Msg(cid, v)).is_err() {
                    return;
                }
            }
            // the line itself may hold a secret: not logged
            Err(e) => eprintln!("taunus-accountsd: request is not JSON (column {})", e.column()),
        }
    }
    let _ = tx.send(Ev::Gone(cid));
}

impl Daemon {
    /// Sends the state to a new client and reads its requests in a thread.
    pub(crate) fn add_client(&mut self, mut s: UnixStream) {
        self.last_cid += 1;
        let cid = self.last_cid;
        if !send(&mut s, &self.state()) {
            return;
        }
        let Ok(r) = s.try_clone() else { return };
        self.clients.insert(cid, s);
        let tx = self.tx.clone();
        std::thread::spawn(move || read_requests(r, cid, tx));
    }
}
