//! The microphones (pw-record) and the socket clients connect to.
use crate::{socket_path, wake, Ev};
use std::io::Read;
use std::os::unix::net::UnixListener;
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// 16 kHz mono s16 from PipeWire in 80 ms chunks; pw-record is restarted if it ends.
pub fn spawn_mic(tx: Sender<Ev>) {
    std::thread::spawn(move || loop {
        let child = Command::new("pw-record")
            .args(["--rate", "16000", "--channels", "1", "--format", "s16", "--raw", "-"])
            .env("PIPEWIRE_PROPS", "{ media.role = Communication node.name = taunus-voice }")
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        match child {
            Ok(mut c) => {
                let mut out = c.stdout.take().unwrap();
                let mut buf = vec![0u8; wake::STEP * 2];
                while out.read_exact(&mut buf).is_ok() {
                    let pcm =
                        buf.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
                    if tx.send(Ev::Audio(pcm)).is_err() {
                        let _ = c.kill();
                        return;
                    }
                }
                let _ = c.kill();
                let _ = c.wait();
                eprintln!("taunus-voice: microphone stream ended, restarting");
            }
            Err(e) => eprintln!("taunus-voice: pw-record: {e}"),
        }
        std::thread::sleep(Duration::from_secs(2));
    });
}

pub fn spawn_server(tx: Sender<Ev>) {
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    let l = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-voice: {}: {e}", path.display());
            std::process::exit(1);
        }
    };
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            // a client that stops reading is dropped (its write fails) instead of stopping us
            let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(500)));
            if tx.send(Ev::Client(s)).is_err() {
                break;
            }
        }
    });
}
