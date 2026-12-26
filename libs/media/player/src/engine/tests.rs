use super::*;
use crate::Sink;
use std::time::{Duration, Instant};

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

/// Keeps what it is given; a write waits while the test holds the gate.
struct Fake {
    got: Arc<Mutex<Vec<i16>>>,
    gate: Arc<Mutex<()>>,
}

impl Sink for Fake {
    fn write(&mut self, s: &[i16]) -> std::io::Result<()> {
        let _open = self.gate.lock().unwrap();
        self.got.lock().unwrap().extend_from_slice(s);
        Ok(())
    }
    fn close(&mut self) {}
    fn done(&mut self) -> bool {
        true
    }
}

fn play(secs: u32, gate: &Arc<Mutex<()>>) -> (tempfile::TempDir, Player, Arc<Mutex<Vec<i16>>>) {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("a.wav");
    wav(&file, secs);
    let got = Arc::new(Mutex::new(Vec::new()));
    let (out, gate) = (got.clone(), gate.clone());
    let open: Open =
        Box::new(move |_, _| Ok(Box::new(Fake { got: out.clone(), gate: gate.clone() })));
    (d, Player::with_sink(&file, open), got)
}

/// Paused before it can get far: at most one block is written.
fn play_paused(secs: u32) -> (tempfile::TempDir, Player, Arc<Mutex<Vec<i16>>>) {
    let gate = Arc::new(Mutex::new(()));
    let held = gate.lock().unwrap();
    let playing = play(secs, &gate);
    playing.1.pause(true);
    drop(held);
    wait(&playing.1, |s| s.paused);
    playing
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
    let (_d, p, got) = play(2, &Arc::default());
    let s = wait(&p, |s| s.ended);
    assert_eq!(got.lock().unwrap().len(), 16000);
    assert!(s.error.is_none() && !s.paused);
}

#[test]
fn pause_holds_and_seek_jumps() {
    let (_d, p, got) = play_paused(30);
    let n = got.lock().unwrap().len();
    p.seek(20.0);
    // the seek is handled while paused, and nothing was written up to then
    wait(&p, |s| s.position == 20.0);
    assert_eq!(got.lock().unwrap().len(), n);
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
fn seek_refuses_what_is_no_place() {
    let (_d, p, got) = play_paused(30);
    p.seek(20.0);
    wait(&p, |s| s.position == 20.0);
    p.seek(f64::NAN);
    p.seek(f64::INFINITY);
    got.lock().unwrap().clear();
    p.pause(false);
    let s = wait(&p, |s| s.ended);
    assert!(s.position >= 20.0 && s.error.is_none(), "{s:?}");
    assert!(got.lock().unwrap()[0] >= 19000);

    let (_d, p, _got) = play_paused(30);
    p.seek(20.0);
    wait(&p, |s| s.position == 20.0);
    p.seek(-5.0);
    wait(&p, |s| s.position == 0.0);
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
