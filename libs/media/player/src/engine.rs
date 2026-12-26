//! The playing thread and what it is told.
use crate::decode::Source;
use crate::sink::{pw_play, Open, Sink};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What a full pipe and `pw-play` hold: how far the decoder is ahead of the ear, in bytes.
const AHEAD: f64 = 80_000.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// seconds
    pub position: f64,
    pub paused: bool,
    /// played to its end
    pub ended: bool,
    pub error: Option<String>,
}

enum Command {
    Pause(bool),
    Seek(f64),
}

/// A file being played. Dropping it stops the sound.
pub struct Player {
    commands: Sender<Command>,
    status: Arc<Mutex<Status>>,
}

impl Player {
    pub fn start(path: &Path) -> Player {
        Player::with_sink(path, Box::new(pw_play))
    }

    /// With another output than the speakers.
    pub fn with_sink(path: &Path, open: Open) -> Player {
        let (commands, rx) = channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let (path, shared): (PathBuf, _) = (path.to_path_buf(), status.clone());
        std::thread::spawn(move || {
            if let Err(e) = run(&path, &open, &rx, &shared) {
                eprintln!("player: {}: {e}", path.display());
                shared.lock().unwrap_or_else(|p| p.into_inner()).error = Some(e);
            }
        });
        Player { commands, status }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn pause(&self, paused: bool) {
        let _ = self.commands.send(Command::Pause(paused));
    }

    pub fn seek(&self, secs: f64) {
        let _ = self.commands.send(Command::Seek(secs));
    }
}

/// Ok when it ends or the [`Player`] is gone.
fn run(
    path: &Path,
    open: &Open,
    commands: &Receiver<Command>,
    status: &Mutex<Status>,
) -> Result<(), String> {
    let set = |f: &dyn Fn(&mut Status)| f(&mut status.lock().unwrap_or_else(|p| p.into_inner()));
    let mut source = Source::open(path)?;
    let mut sink: Option<Box<dyn Sink>> = None;
    // seconds: where this stretch began, how much of it was written, and what was last heard
    let (mut from, mut written, mut heard) = (0.0f64, 0.0f64, 0.0f64);
    let mut paused = false;
    let mut drained = false;
    loop {
        let command = if paused {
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
        match command {
            Some(Command::Pause(on)) if on != paused => {
                paused = on;
                if on {
                    // cut off now, and go on later from what was heard
                    sink = None;
                    source.seek(heard)?;
                    (from, written, drained) = (heard, 0.0, false);
                }
                set(&|s| s.paused = on);
            }
            Some(Command::Pause(_)) => {}
            Some(Command::Seek(to)) => {
                sink = None;
                source.seek(to)?;
                (from, written, heard, drained) = (to, 0.0, to, false);
                set(&|s| s.position = to);
            }
            None => {}
        }
        if paused {
            continue;
        }
        if drained {
            if sink.as_mut().is_none_or(|s| s.done()) {
                set(&|s| s.ended = true);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let Some(block) = source.next()? else {
            if let Some(s) = &mut sink {
                s.close();
            }
            drained = true;
            continue;
        };
        if sink.is_none() {
            sink = Some(open(block.rate, block.channels).map_err(|e| e.to_string())?);
        }
        let per_second = f64::from(block.rate) * f64::from(block.channels.max(1));
        if let Some(s) = &mut sink {
            s.write(&block.samples).map_err(|e| format!("output: {e}"))?;
        }
        written += block.samples.len() as f64 / per_second;
        heard = from + (written - AHEAD / (per_second * 2.0)).max(0.0);
        set(&|s| s.position = heard);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Mono 8 kHz, one second a thousand samples apart in value.
    fn wav(path: &Path, secs: u32) {
        let pcm: Vec<u8> =
            (0..secs * 8000).flat_map(|i| ((i / 8000 * 1000) as i16).to_le_bytes()).collect();
        let mut w = b"RIFF".to_vec();
        w.extend((36 + pcm.len() as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend([16, 0, 0, 0, 1, 0, 1, 0]);
        w.extend(8000u32.to_le_bytes());
        w.extend(16000u32.to_le_bytes());
        w.extend([2, 0, 16, 0]);
        w.extend(b"data");
        w.extend((pcm.len() as u32).to_le_bytes());
        w.extend(pcm);
        std::fs::write(path, w).unwrap();
    }

    struct Fake(Arc<Mutex<Vec<i16>>>, Duration);

    impl Sink for Fake {
        fn write(&mut self, s: &[i16]) -> std::io::Result<()> {
            std::thread::sleep(self.1);
            self.0.lock().unwrap().extend_from_slice(s);
            Ok(())
        }
        fn close(&mut self) {}
        fn done(&mut self) -> bool {
            true
        }
    }

    fn play(secs: u32, slow: Duration) -> (tempfile::TempDir, Player, Arc<Mutex<Vec<i16>>>) {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.wav");
        wav(&file, secs);
        let got = Arc::new(Mutex::new(Vec::new()));
        let out = got.clone();
        let player =
            Player::with_sink(&file, Box::new(move |_, _| Ok(Box::new(Fake(out.clone(), slow)))));
        (d, player, got)
    }

    fn wait(p: &Player, what: impl Fn(&Status) -> bool) -> Status {
        let t = Instant::now();
        while !what(&p.status()) {
            assert!(t.elapsed() < Duration::from_secs(10), "{:?}", p.status());
            std::thread::sleep(Duration::from_millis(5));
        }
        p.status()
    }

    #[test]
    fn plays_to_the_end() {
        let (_d, p, got) = play(2, Duration::ZERO);
        let s = wait(&p, |s| s.ended);
        assert_eq!(got.lock().unwrap().len(), 16000);
        assert!(s.error.is_none() && !s.paused);
    }

    #[test]
    fn pause_holds_and_seek_jumps() {
        let (_d, p, got) = play(30, Duration::from_millis(5));
        p.pause(true);
        wait(&p, |s| s.paused);
        let n = got.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(got.lock().unwrap().len(), n);
        p.seek(20.0);
        wait(&p, |s| s.position == 20.0);
        got.lock().unwrap().clear();
        p.pause(false);
        wait(&p, |s| s.ended);
        let got = got.lock().unwrap();
        // from the twentieth second on
        assert!(
            got[0] >= 19000 && got[0] <= 20000 && got.len() <= 11 * 8000,
            "{} {}",
            got[0],
            got.len()
        );
    }

    #[test]
    fn not_a_sound_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("x.mp3"), "text").unwrap();
        let p = Player::with_sink(
            &d.path().join("x.mp3"),
            Box::new(|_, _| Err(std::io::Error::other("unused"))),
        );
        wait(&p, |s| s.error.is_some());
    }
}
