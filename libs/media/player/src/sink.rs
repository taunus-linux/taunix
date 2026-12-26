//! Where the samples go: `pw-play` reading them from its stdin. Dropping it cuts the sound off.
use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};

pub trait Sink: Send {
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
        !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for PwPlay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
