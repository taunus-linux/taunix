//! The handle on a playing file: what it is told and what it says.
use crate::playback;
use crate::sink::{pw_play, Open};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// seconds
    pub position: f64,
    pub paused: bool,
    /// played to its end
    pub ended: bool,
    /// why playing stopped: the file cannot be read or decoded, or the output fails
    pub error: Option<String>,
}

pub enum Command {
    Pause(bool),
    /// seconds, finite and not negative
    Seek(f64),
}

pub fn lock(status: &Mutex<Status>) -> MutexGuard<'_, Status> {
    status.lock().unwrap_or_else(|p| p.into_inner())
}

/// A file being played. Dropping it stops the sound.
pub struct Player {
    commands: Sender<Command>,
    status: Arc<Mutex<Status>>,
}

impl Player {
    /// Plays `path` through `pw-play` on its own thread. Failures show up in [`Status::error`].
    pub fn start(path: &Path) -> Player {
        Player::with_sink(path, Box::new(pw_play))
    }

    /// With another output than the speakers.
    pub fn with_sink(path: &Path, open: Open) -> Player {
        let (commands, rx) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let (path, shared): (PathBuf, _) = (path.to_path_buf(), status.clone());
        std::thread::spawn(move || {
            if let Err(e) = playback::run(&path, &open, &rx, &shared) {
                eprintln!("player: {}: {e}", path.display());
                lock(&shared).error = Some(e);
            }
        });
        Player { commands, status }
    }

    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    pub fn pause(&self, paused: bool) {
        self.send(Command::Pause(paused));
    }

    /// Jumps to `secs` from the start; negative is the start, NaN and infinity are ignored.
    pub fn seek(&self, secs: f64) {
        if secs.is_finite() {
            self.send(Command::Seek(secs.max(0.0)));
        }
    }

    fn send(&self, command: Command) {
        // fails only when the thread is gone, and then the status already says ended or error
        let _ = self.commands.send(command);
    }
}

#[cfg(test)]
mod tests;
