//! Where the samples go: `pw-play` reading them from its stdin. Dropping it cuts the sound off.
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};

/// An output for interleaved 16 bit samples. Dropping it cuts the sound off.
pub trait Sink: Send {
    /// Blocks while the output is full; an error ends the playing.
    fn write(&mut self, samples: &[i16]) -> std::io::Result<()>;
    /// No more samples.
    fn close(&mut self);
    /// All of it has been heard (after `close`).
    fn done(&mut self) -> bool;
}

/// Starts a sink for this rate and number of channels.
pub type Open = Box<dyn Fn(u32, u16) -> std::io::Result<Box<dyn Sink>> + Send>;

struct PwPlay {
    child: Child,
    input: Option<ChildStdin>,
}

pub fn pw_play(rate: u32, channels: u16) -> std::io::Result<Box<dyn Sink>> {
    let mut child = Command::new("pw-play")
        .args([
            "--rate",
            &rate.to_string(),
            "--channels",
            &channels.to_string(),
            "--format",
            "s16",
            "--media-role",
            "Music",
            "--raw",
            "-",
        ])
        .stdin(Stdio::piped())
        .spawn()?;
    let input = child.stdin.take();
    Ok(Box::new(PwPlay { child, input }))
}

impl Sink for PwPlay {
    fn write(&mut self, samples: &[i16]) -> std::io::Result<()> {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.input.as_mut().ok_or_else(|| std::io::Error::other("closed"))?.write_all(&bytes)
    }

    fn close(&mut self) {
        self.input = None;
    }

    fn done(&mut self) -> bool {
        match self.child.try_wait() {
            Ok(None) => return false,
            Ok(Some(status)) if !status.success() => eprintln!("player: pw-play: {status}"),
            Ok(Some(_)) => {}
            Err(e) => eprintln!("player: pw-play: {e}"),
        }
        true
    }
}

impl Drop for PwPlay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_player_is_done() {
        // stands in for pw-play: nothing is heard
        let child = Command::new("false").spawn().unwrap();
        let mut sink = PwPlay { child, input: None };
        sink.child.wait().unwrap();
        assert!(sink.done());
    }
}
