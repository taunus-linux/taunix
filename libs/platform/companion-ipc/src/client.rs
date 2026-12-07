//! The blocking client of the session programs.
use crate::{ClientKind, FromLink, ToLink, MAX_LINE, SOCKET};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The writing half; cheap to clone, usable from any thread.
#[derive(Clone)]
pub struct Sender(Arc<Mutex<UnixStream>>);

impl Sender {
    pub fn send(&self, m: &ToLink) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(m)?;
        line.push(b'\n');
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write_all(&line)
    }
}

/// The reading half: blocks for the next message; ends when linkd closes.
pub struct Receiver(BufReader<UnixStream>);

impl Iterator for Receiver {
    type Item = FromLink;
    fn next(&mut self) -> Option<FromLink> {
        loop {
            let mut line = String::new();
            let n = (&mut self.0).take(MAX_LINE as u64).read_line(&mut line).ok()?;
            if n == 0 || !line.ends_with('\n') {
                return None;
            }
            // a message of a newer linkd is skipped
            if let Ok(m) = serde_json::from_str(&line) {
                return Some(m);
            }
        }
    }
}

pub fn connect(kind: ClientKind) -> std::io::Result<(Sender, Receiver)> {
    connect_to(Path::new(SOCKET), kind)
}

pub fn connect_to(socket: &Path, kind: ClientKind) -> std::io::Result<(Sender, Receiver)> {
    let s = UnixStream::connect(socket)?;
    let send = Sender(Arc::new(Mutex::new(s.try_clone()?)));
    send.send(&ToLink::Hello(kind))?;
    Ok((send, Receiver(BufReader::new(s))))
}

/// The connection of one file transfer ([`FromLink::Transfer`]): raw bytes both ways after this.
pub fn transfer(socket: &Path, conn: u64) -> std::io::Result<UnixStream> {
    let mut s = UnixStream::connect(socket)?;
    let mut line = serde_json::to_vec(&ToLink::Transfer(conn))?;
    line.push(b'\n');
    s.write_all(&line)?;
    Ok(s)
}
