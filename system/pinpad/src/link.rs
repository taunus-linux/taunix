//! The line to taunus-authd, which started this program: it alone checks codes and stores the
//! passcode. One request, one answer line (`ok`, `wrong`, `wait SECONDS`, ...).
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
        Status::parse(&self.ask_logged("status"))
    }

    pub fn check(&mut self, code: &str) -> String {
        self.ask_logged(&format!("check {code}"))
    }

    pub fn set(&mut self, old: Option<&str>, new: Option<&str>) -> String {
        self.ask_logged(&format!("passcode {} {}", old.unwrap_or("-"), new.unwrap_or("-")))
    }

    /// The answer, or "" if the line failed. The request holds codes: only the error is logged.
    fn ask_logged(&mut self, request: &str) -> String {
        self.ask(request)
            .inspect_err(|e| eprintln!("taunus-pinpad: authd: {e}"))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::IntoRawFd;

    fn pair() -> (Link, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        // SAFETY: the descriptor is given up by `ours` and used only by the link
        (unsafe { Link::from_fd(ours.into_raw_fd()) }, theirs)
    }

    #[test]
    fn the_answer_line_is_passed_on() {
        let (mut link, mut authd) = pair();
        writeln!(authd, "wrong").unwrap();
        assert_eq!(link.check("1234"), "wrong");
    }

    #[test]
    fn a_closed_line_answers_nothing() {
        let (mut link, authd) = pair();
        drop(authd);
        assert_eq!(link.check("1234"), "");
        assert_eq!(link.set(None, Some("1234")), "");
        assert!(link.status().is_none());
    }
}
