//! The socket's clients: accepting them, reading their requests and sending them the state.
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::Sender;
use std::time::Duration;
use taunus_clockd::{now_ms, Clock};

pub enum Ev {
    Client(UnixStream),
    Msg(serde_json::Value),
    Gone(u64),
}

/// Hands every new connection to the main loop.
pub fn accept(listener: UnixListener, tx: Sender<Ev>) {
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let s = match s {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("taunus-clockd: accept: {e}");
                    // e.g. out of file descriptors: do not spin on it
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                }
            };
            // a client that stops reading is dropped (its write fails) instead of stopping us
            if let Err(e) = s.set_write_timeout(Some(Duration::from_millis(500))) {
                eprintln!("taunus-clockd: client write timeout: {e}");
            }
            if tx.send(Ev::Client(s)).is_err() {
                break;
            }
        }
    });
}

/// Sends the lines of `r` to the main loop, then that client `id` is gone.
fn read(id: u64, r: UnixStream, tx: Sender<Ev>) {
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str(&line) {
                // a failed send means the main loop is gone, and we with it
                Ok(v) => drop(tx.send(Ev::Msg(v))),
                Err(e) => eprintln!("taunus-clockd: ignoring a request that is not JSON: {e}"),
            }
        }
        let _ = tx.send(Ev::Gone(id));
    });
}

#[derive(Default)]
pub struct Clients {
    list: Vec<(u64, UnixStream)>,
    last_id: u64,
}

impl Clients {
    /// Sends a new client the state and reads its requests.
    pub fn add(&mut self, s: UnixStream, clock: &Clock, tx: &Sender<Ev>) {
        self.last_id += 1;
        match s.try_clone() {
            Ok(r) => read(self.last_id, r, tx.clone()),
            Err(e) => eprintln!("taunus-clockd: cannot read a client's requests: {e}"),
        }
        let mut new = vec![(self.last_id, s)];
        send_state(&mut new, clock);
        self.list.append(&mut new);
    }

    pub fn remove(&mut self, id: u64) {
        self.list.retain(|c| c.0 != id);
    }

    pub fn broadcast(&mut self, clock: &Clock) {
        send_state(&mut self.list, clock);
    }
}

/// Writes the state to each client; those that cannot take it are dropped.
fn send_state(clients: &mut Vec<(u64, UnixStream)>, clock: &Clock) {
    let line = format!("{}\n", serde_json::json!({ "clock": clock, "now": now_ms() }));
    clients.retain_mut(|(_, s)| s.write_all(line.as_bytes()).is_ok());
}
