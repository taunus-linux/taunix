//! The playing thread: decoded blocks go to the sink, and commands move where it is.
use crate::decode::Source;
use crate::engine::{lock, Command, Status};
use crate::sink::{Open, Sink};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::Duration;

/// What a full pipe and `pw-play` hold: how far the decoder is ahead of the ear, in bytes.
const AHEAD: f64 = 80_000.0;

struct Playback<'a> {
    source: Source,
    open: &'a Open,
    sink: Option<Box<dyn Sink>>,
    status: &'a Mutex<Status>,
    /// seconds: where this stretch began
    from: f64,
    /// seconds of this stretch written to the sink
    written: f64,
    /// seconds: what was last heard
    heard: f64,
    paused: bool,
    /// all of the file is written, the sink is playing the rest
    drained: bool,
}

/// Ok when it ends or the [`Player`](crate::Player) is gone.
pub fn run(
    path: &Path,
    open: &Open,
    commands: &Receiver<Command>,
    status: &Mutex<Status>,
) -> Result<(), String> {
    let mut playback = Playback {
        source: Source::open(path)?,
        open,
        sink: None,
        status,
        from: 0.0,
        written: 0.0,
        heard: 0.0,
        paused: false,
        drained: false,
    };
    loop {
        let command = if playback.paused {
            match commands.recv() {
                Ok(c) => Some(c),
                Err(_) => return Ok(()),
            }
        } else {
            match commands.try_recv() {
                Ok(c) => Some(c),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        };
        if let Some(command) = command {
            playback.apply(command)?;
        }
        if playback.paused {
            continue;
        }
        if !playback.drained {
            playback.write_block()?;
        } else if playback.sink.as_mut().is_none_or(|s| s.done()) {
            lock(status).ended = true;
            return Ok(());
        } else {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Playback<'_> {
    fn apply(&mut self, command: Command) -> Result<(), String> {
        match command {
            Command::Pause(on) if on != self.paused => {
                self.paused = on;
                if on {
                    // cut off now, and go on later from what was heard
                    self.rewind(self.heard)?;
                }
                lock(self.status).paused = on;
            }
            Command::Pause(_) => {}
            Command::Seek(to) => {
                self.rewind(to)?;
                self.heard = to;
                lock(self.status).position = to;
            }
        }
        Ok(())
    }

    /// Silences the sink and makes `to` the start of the next stretch.
    fn rewind(&mut self, to: f64) -> Result<(), String> {
        self.sink = None;
        self.source.seek(to)?;
        (self.from, self.written, self.drained) = (to, 0.0, false);
        Ok(())
    }

    /// Hands the next block to the sink, opening it first; at the end of the file closes it.
    fn write_block(&mut self) -> Result<(), String> {
        let Some(block) = self.source.next()? else {
            if let Some(s) = &mut self.sink {
                s.close();
            }
            self.drained = true;
            return Ok(());
        };
        let sink = match &mut self.sink {
            Some(s) => s,
            none => {
                none.insert((self.open)(block.rate, block.channels).map_err(|e| e.to_string())?)
            }
        };
        sink.write(&block.samples).map_err(|e| format!("output: {e}"))?;
        let per_second = f64::from(block.rate) * f64::from(block.channels.max(1));
        self.written += block.samples.len() as f64 / per_second;
        self.heard = self.from + (self.written - AHEAD / (per_second * 2.0)).max(0.0);
        lock(self.status).position = self.heard;
        Ok(())
    }
}
