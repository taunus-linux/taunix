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
    /// Writes one line; fails when `m` cannot be encoded or linkd is gone.
    pub fn send(&self, m: &ToLink) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(m)?;
        line.push(b'\n');
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write_all(&line)
    }
}

/// The reading half: blocks for the next message. Ends when linkd closes, and also (logged) on a
/// read error or a line that is cut off or longer than [`MAX_LINE`].
pub struct Receiver(BufReader<UnixStream>);

impl Iterator for Receiver {
    type Item = FromLink;
    fn next(&mut self) -> Option<FromLink> {
        loop {
            let mut line = String::new();
            let n = match (&mut self.0).take(MAX_LINE as u64).read_line(&mut line) {
                Ok(n) => n,
                Err(e) => {
                    eprintln!("companion-ipc: reading from linkd: {e}");
                    return None;
                }
            };
            if n == 0 {
                return None;
            }
            if !line.ends_with('\n') {
                eprintln!("companion-ipc: a line from linkd is cut off or too long");
                return None;
            }
            // a message of a newer linkd is skipped
            match serde_json::from_str(&line) {
                Ok(m) => return Some(m),
                // the error's text can quote values of the line (codes, nonces): only its kind
                Err(e) => eprintln!("companion-ipc: skipped a message ({:?})", e.classify()),
            }
        }
    }
}

/// [`connect_to`] the [`SOCKET`].
pub fn connect(kind: ClientKind) -> std::io::Result<(Sender, Receiver)> {
    connect_to(Path::new(SOCKET), kind)
}

/// Connects to linkd at `socket` and says hello as `kind`; fails when nothing listens there.
pub fn connect_to(socket: &Path, kind: ClientKind) -> std::io::Result<(Sender, Receiver)> {
    let s = UnixStream::connect(socket)?;
    let send = Sender(Arc::new(Mutex::new(s.try_clone()?)));
    send.send(&ToLink::Hello(kind))?;
    Ok((send, Receiver(BufReader::new(s))))
}

/// The connection of one file transfer ([`FromLink::Transfer`], whose `conn` this takes): raw bytes
/// both ways after this. Fails when linkd cannot be reached.
pub fn transfer(socket: &Path, conn: u64) -> std::io::Result<UnixStream> {
    let mut s = UnixStream::connect(socket)?;
    let mut line = serde_json::to_vec(&ToLink::Transfer(conn))?;
    line.push(b'\n');
    s.write_all(&line)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn received(bytes: &[u8]) -> Vec<FromLink> {
        let (mut linkd, ours) = UnixStream::pair().unwrap();
        linkd.write_all(bytes).unwrap();
        drop(linkd);
        Receiver(BufReader::new(ours)).collect()
    }

    #[test]
    fn unknown_messages_are_skipped() {
        let got = received(b"{\"newer\":1}\nnot json\n{\"gone\":7}\n");
        assert_eq!(got, [FromLink::Gone(7)]);
    }

    #[test]
    fn a_cut_off_line_ends_the_messages() {
        assert_eq!(received(b"{\"gone\":1}\n{\"gone\":2}"), [FromLink::Gone(1)]);
    }
}
