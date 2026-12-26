//! Playing one answer: pw-play reads 16-bit mono from its stdin while the next sentences are still
//! being made. Dropping the sender lets it play to the end; `stop` cuts it off.
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

/// Starts the player; `done` runs when it has finished or was stopped.
pub fn start(
    rate: u32,
    stop: Arc<AtomicBool>,
    done: impl FnOnce() + Send + 'static,
) -> Sender<Vec<i16>> {
    let (tx, rx) = channel::<Vec<i16>>();
    std::thread::spawn(move || {
        let child = Command::new("pw-play")
            .args([
                "--rate",
                &rate.to_string(),
                "--channels",
                "1",
                "--format",
                "s16",
                "--media-role",
                "Assistant",
                "--raw",
                "-",
            ])
            .env("PIPEWIRE_PROPS", "{ node.name = taunus-voice-speech }")
            .stdin(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        match child {
            Ok(mut c) => {
                play(&mut c, rx, &stop);
                if stop.load(Ordering::Relaxed) {
                    let _ = c.kill();
                }
                let _ = c.wait();
            }
            Err(e) => eprintln!("taunus-voice: pw-play: {e}"),
        }
        done();
    });
    tx
}

fn play(c: &mut Child, rx: std::sync::mpsc::Receiver<Vec<i16>>, stop: &AtomicBool) {
    let mut input = c.stdin.take().unwrap();
    for pcm in rx {
        // in small pieces, so a stop is heard at once
        for part in pcm.chunks(2048) {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let bytes: Vec<u8> = part.iter().flat_map(|s| s.to_le_bytes()).collect();
            if input.write_all(&bytes).is_err() {
                return;
            }
        }
    }
    // stdin closes here: pw-play plays what it has and ends
}
