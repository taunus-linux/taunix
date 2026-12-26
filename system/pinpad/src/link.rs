//! The line to taunus-authd, which started this program: it alone checks codes and stores the passcode. One
//! request, one answer line (`ok`, `wrong`, `wait SECONDS`, ...).
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use taunus_core::authd::Status;

pub struct Link(BufReader<UnixStream>);

impl Link {
    /// # Safety
    /// `fd` is the open socket authd passed, used nowhere else.
    pub unsafe fn from_fd(fd: RawFd) -> Link {
        Link(BufReader::new(UnixStream::from_raw_fd(fd)))
    }

    pub fn ask(&mut self, request: &str) -> Result<String, String> {
        writeln!(self.0.get_mut(), "{request}").map_err(|e| e.to_string())?;
        let mut line = String::new();
        match self.0.read_line(&mut line) {
            Ok(0) => Err("authd closed the line".into()),
            Ok(_) => Ok(line.trim().to_string()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn status(&mut self) -> Option<Status> {
        self.ask("status").ok().and_then(|r| Status::parse(&r))
    }

    pub fn check(&mut self, code: &str) -> String {
        self.ask(&format!("check {code}")).unwrap_or_default()
    }

    pub fn set(&mut self, old: Option<&str>, new: Option<&str>) -> String {
        self.ask(&format!("passcode {} {}", old.unwrap_or("-"), new.unwrap_or("-")))
            .unwrap_or_default()
    }
}
