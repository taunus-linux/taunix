//! Fetching a model file.
use crate::models::{models_dir, Model};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Download `m` into the models folder (resumes a partial download). `progress` gets 0..1.
/// Uses wget (busybox has it, with TLS through ssl_client).
pub fn download(
    m: &Model,
    stop: &Arc<AtomicBool>,
    mut progress: impl FnMut(f32),
) -> Result<(), String> {
    let dir = models_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let part = dir.join(format!("{}.part", m.file));
    let mut child = Command::new("wget")
        .args(["-q", "-c", "-O"])
        .arg(&part)
        .arg(m.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("wget: {e}"))?;
    loop {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
        let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        progress((have as f32 / m.size as f32).min(1.0));
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let mut err = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = e.read_to_string(&mut err);
            }
            let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if !status.success() || have != m.size {
                return Err(if err.trim().is_empty() {
                    format!("download failed ({have} of {} bytes)", m.size)
                } else {
                    err.trim().to_string()
                });
            }
            std::fs::rename(&part, dir.join(m.file)).map_err(|e| e.to_string())?;
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}
