//! TAUNUS_WEB_DUMP=/path.png: the composed picture as a file (debugging without a screen).
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::path::Path;
use std::time::Duration;

/// Writes at most once a second and always the newest picture in the end, on its own thread.
pub(super) fn dump(buf: &SharedPixelBuffer<Rgba8Pixel>) {
    static TX: std::sync::OnceLock<Option<std::sync::mpsc::Sender<SharedPixelBuffer<Rgba8Pixel>>>> =
        std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let path = std::env::var_os("TAUNUS_WEB_DUMP")?;
        let (tx, rx) = std::sync::mpsc::channel::<SharedPixelBuffer<Rgba8Pixel>>();
        std::thread::spawn(move || {
            while let Ok(mut buf) = rx.recv() {
                std::thread::sleep(Duration::from_secs(1));
                while let Ok(b) = rx.try_recv() {
                    buf = b;
                }
                if let Err(e) = write_png(&buf, Path::new(&path)) {
                    eprintln!("taunus-browser: TAUNUS_WEB_DUMP: {e}");
                }
            }
        });
        Some(tx)
    });
    if let Some(tx) = tx {
        let _ = tx.send(buf.clone());
    }
}

fn write_png(buf: &SharedPixelBuffer<Rgba8Pixel>, path: &Path) -> Result<(), String> {
    let rgb: Vec<u8> = buf.as_bytes().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let img = taunus_wallpaper::Image { w: buf.width() as usize, h: buf.height() as usize, rgb };
    taunus_wallpaper::write_png(&img, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwritable_dump_is_reported() {
        let buf = SharedPixelBuffer::<Rgba8Pixel>::new(2, 2);
        let missing = Path::new("/nonexistent-taunus-dir/dump.png");
        assert!(write_png(&buf, missing).is_err());
    }
}
