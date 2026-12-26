//! Playing a ringtone: pw-play in a loop, on a thread of its own.
use crate::{chime, resolve};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// A ringtone that is playing. It loops until this is dropped.
pub struct Player {
    stop: Arc<AtomicBool>,
}

impl Player {
    /// `role`: the PipeWire media role ("Alarm", "Notification").
    /// An unknown `id` plays the Chime. If `pw-play` cannot be started, that is logged and
    /// nothing plays.
    pub fn start(id: &str, role: &str) -> Player {
        let stop = Arc::new(AtomicBool::new(false));
        let (s, id, role) = (stop.clone(), id.to_string(), role.to_string());
        std::thread::spawn(move || {
            let file = resolve(&id).path;
            looping(file.as_deref(), &s, chime::file, |path| {
                Command::new("pw-play").args(["--media-role", &role]).arg(path).spawn()
            });
        });
        Player { stop }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Play `file` (None: the Chime, made by `chime`) again and again. A file the player gives up on
/// is replaced by the Chime.
fn looping(
    file: Option<&Path>,
    stop: &AtomicBool,
    chime: impl Fn() -> PathBuf,
    play: impl Fn(&Path) -> std::io::Result<Child>,
) {
    let mut file = file.map(Path::to_path_buf);
    let mut builtin = None;
    while !stop.load(Ordering::Relaxed) {
        let path = file.clone().unwrap_or_else(|| builtin.get_or_insert_with(&chime).clone());
        let child = match play(&path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("ringtones: cannot start the player: {e}");
                return;
            }
        };
        let Some(status) = wait_unless_stopped(child, stop) else {
            return;
        };
        if !status.success() {
            eprintln!("ringtones: {} did not play ({status})", path.display());
            if file.take().is_none() {
                // not even the Chime (no sound server yet): try again, but not in a busy loop
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

/// How `child` ended; None when `stop` was set first (the child is killed).
fn wait_unless_stopped(mut child: Child, stop: &AtomicBool) -> Option<ExitStatus> {
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_file_that_does_not_play_becomes_the_chime() {
        let stop = AtomicBool::new(false);
        let played = Mutex::new(Vec::new());
        let chime = || PathBuf::from("/nonexistent/chime.wav");
        looping(Some(Path::new("/nonexistent/bad.mp3")), &stop, chime, |p| {
            let mut played = played.lock().unwrap();
            played.push(p.to_path_buf());
            if played.len() == 3 {
                stop.store(true, Ordering::Relaxed);
            }
            // fails for the bad file, works for everything else
            Command::new(if p.ends_with("bad.mp3") { "false" } else { "true" }).spawn()
        });
        let played = played.into_inner().unwrap();
        assert!(played[0].ends_with("bad.mp3"));
        assert!(played[1..].iter().all(|p| p.ends_with("chime.wav")), "{played:?}");
    }
}
