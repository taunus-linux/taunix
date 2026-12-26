//! The built-in ringtone: a soft bell-like rising arpeggio (C6 E6 G6 C7) and a pause, ~1.6 s,
//! made on the device.
use std::path::PathBuf;

const RATE: u32 = 48000;

fn samples() -> Vec<f32> {
    let total = (RATE as f32 * 1.6) as usize;
    let mut buf = vec![0f32; total];
    for (k, f) in [1046.5f32, 1318.5, 1568.0, 2093.0].iter().enumerate() {
        let start = (k as f32 * 0.16 * RATE as f32) as usize;
        for i in 0..(RATE as usize * 7 / 10) {
            if start + i >= total {
                break;
            }
            let t = i as f32 / RATE as f32;
            let env = (-t * 6.0).exp() * (t * 400.0).min(1.0);
            let w = t * f * std::f32::consts::TAU;
            buf[start + i] += env * (w.sin() + 0.3 * (2.0 * w).sin() + 0.1 * (3.0 * w).sin());
        }
    }
    buf.iter().map(|v| v * 0.3).collect()
}

/// 16 bit mono WAV.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let pcm: Vec<u8> = samples
        .iter()
        .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .collect();
    let n = pcm.len() as u32;
    let mut w = Vec::with_capacity(44 + pcm.len());
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + n).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&RATE.to_le_bytes());
    w.extend_from_slice(&(RATE * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&n.to_le_bytes());
    w.extend_from_slice(&pcm);
    w
}

/// The Chime as a file in the runtime directory (written again by each player).
pub fn file() -> PathBuf {
    let path = taunus_core::paths::runtime_dir().join("taunus-ringtone.wav");
    // atomically: another player may be reading it
    if let Err(e) = taunus_core::paths::write_atomic(&path, &wav(&samples()), None) {
        eprintln!("ringtones: {}: {e}", path.display());
    }
    path
}
