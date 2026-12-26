//! The clients of the socket: what goes to them and what comes from them.
use crate::Ev;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;

struct Client {
    id: u64,
    s: UnixStream,
    llm: String,
}

#[derive(Default)]
pub struct Clients(Vec<Client>);

impl Clients {
    /// A new connection: its lines come as `Ev::Msg`; it gets the state at once.
    pub fn add(&mut self, s: UnixStream, tx: &Sender<Ev>, state: &str) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        match s.try_clone() {
            Ok(r) => read(id, r, tx.clone()),
            Err(e) => eprintln!("taunus-voice: client {id} cannot be read: {e}"),
        }
        let mut new = Clients(vec![Client { id, s, llm: String::new() }]);
        new.send(serde_json::json!({ "voice": state }));
        self.0.append(&mut new.0);
    }

    /// To every client; one that cannot be written to is dropped.
    pub fn send(&mut self, msg: Value) {
        let line = format!("{msg}\n");
        self.0.retain_mut(|c| c.s.write_all(line.as_bytes()).is_ok());
    }

    pub fn send_to(&mut self, id: u64, msg: Value) {
        if let Some(c) = self.0.iter_mut().find(|c| c.id == id) {
            // a failed write shows again at the next broadcast, which drops the client
            let _ = c.s.write_all(format!("{msg}\n").as_bytes());
        }
    }

    /// What a client reported about its language model.
    pub fn set_llm(&mut self, id: u64, llm: &str) {
        if let Some(c) = self.0.iter_mut().find(|c| c.id == id) {
            c.llm = llm.to_string();
        }
    }

    pub fn llm_ready(&self) -> bool {
        self.0.iter().any(|c| c.llm == "ready")
    }

    pub fn remove(&mut self, id: u64) {
        self.0.retain(|c| c.id != id);
    }
}

/// A line from a client; what is not JSON is reported and left out.
fn parse(id: u64, line: &str) -> Option<Value> {
    serde_json::from_str(line)
        .map_err(|e| eprintln!("taunus-voice: client {id}: not a JSON line: {e}"))
        .ok()
}

fn read(id: u64, r: UnixStream, tx: Sender<Ev>) {
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines() {
            let Ok(line) = line else { break };
            if let Some(v) = parse(id, &line) {
                let _ = tx.send(Ev::Msg(id, v));
            }
        }
        let _ = tx.send(Ev::Gone(id));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn bad_lines_are_left_out_and_the_client_goes_on() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let (tx, rx) = channel();
        let mut c = Clients::default();
        c.add(ours, &tx, "idle");
        theirs.write_all(b"nonsense\n{\"llm\":\"ready\"}\n").unwrap();
        let Ok(Ev::Msg(id, v)) = rx.recv() else { panic!("no message") };
        assert_eq!(v["llm"], "ready");
        c.set_llm(id, "ready");
        assert!(c.llm_ready());
        let mut first = String::new();
        BufReader::new(&theirs).read_line(&mut first).unwrap();
        assert_eq!(first, "{\"voice\":\"idle\"}\n");
        c.remove(id);
        assert!(!c.llm_ready());
    }
}
