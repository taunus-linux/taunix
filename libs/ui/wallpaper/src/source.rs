//! What the wallpaper is: Settings' choice (settings.json "wallpaper_mode") of a rendered shape, a plain colour or a
//! picture from ~/Pictures/Backgrounds. Each is named by one id, the "seed" everything else passes around: shapes
//! have small ones (the renderer's seed), a colour has [`SOLID`] set, a picture [`PICTURE`] (a hash of name, time
//! and size, so a replaced file is a new wallpaper).
use std::path::{Path, PathBuf};
use taunus_core::settings::Settings;

pub const PICTURE: u64 = 1 << 63;
pub const SOLID: u64 = 1 << 62;

const MODE_SOLID: i64 = 0;
const MODE_PICTURES: i64 = 2;

/// The pictures of `dir`, by name.
pub fn pictures_in(dir: &Path) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase());
            !hidden && p.is_file() && matches!(ext.as_deref(), Some("jpg" | "jpeg" | "png" | "webp"))
        })
        .collect();
    list.sort();
    list
}

pub fn pictures() -> Vec<PathBuf> {
    pictures_in(&taunus_core::paths::backgrounds_dir())
}

pub fn picture_id(path: &Path) -> u64 {
    let meta = std::fs::metadata(path).ok();
    let time = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let name = path.file_name().map(|n| n.as_encoded_bytes()).unwrap_or_default();
    let stamp = [time.map_or(0, |t| t.as_nanos() as u64), meta.map_or(0, |m| m.len())];
    for b in name.iter().copied().chain(stamp.iter().flat_map(|v| v.to_le_bytes())) {
        hash = (hash ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    (hash & !SOLID) | PICTURE
}

pub fn picture_of(id: u64) -> Option<PathBuf> {
    pictures().into_iter().find(|p| picture_id(p) == id)
}

/// The chosen picture, or the first one if it is gone.
fn chosen(list: &[PathBuf], name: Option<&str>) -> Option<usize> {
    let found = list.iter().position(|p| p.file_name().and_then(|n| n.to_str()) == name);
    found.or_else(|| (!list.is_empty()).then_some(0))
}

fn random() -> u64 {
    let mut b = [0u8; 4];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b))
        .map(|_| u32::from_le_bytes(b) as u64 % 1_000_000)
        .unwrap_or_else(|_| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_micros() as u64 % 1_000_000))
}

fn save(key: &str, value: impl Into<serde_json::Value>) {
    let _ = Settings::save([(key.to_string(), value.into())]);
}

fn new_shape() -> u64 {
    let seed = random();
    save("wallpaper_seed", seed);
    seed
}

/// The id of the wallpaper in use now. Pictures chosen but none there: a shape.
pub fn current_seed() -> u64 {
    let s = Settings::load();
    let mode = s.int("wallpaper_mode");
    if mode == Some(MODE_PICTURES) {
        let list = pictures();
        if let Some(i) = chosen(&list, s.str("wallpaper_picture")) {
            return picture_id(&list[i]);
        }
    }
    let seed = s.get("wallpaper_seed").and_then(|v| v.as_u64()).unwrap_or_else(new_shape);
    if mode == Some(MODE_SOLID) {
        seed | SOLID
    } else {
        seed
    }
}

/// "New wallpaper": the next picture, or a fresh shape or colour. Stored.
pub fn new_seed() -> u64 {
    let s = Settings::load();
    if s.int("wallpaper_mode") == Some(MODE_PICTURES) {
        let list = pictures();
        if let Some(i) = chosen(&list, s.str("wallpaper_picture")) {
            let next = &list[(i + 1) % list.len()];
            save("wallpaper_picture", next.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            return picture_id(next);
        }
    }
    new_shape();
    current_seed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_pictures_and_picks() {
        let d = std::env::temp_dir().join(format!("taunus-wp-source-{}", std::process::id()));
        std::fs::create_dir_all(d.join("folder.png")).unwrap();
        assert_eq!(chosen(&pictures_in(&d), None), None);
        for n in ["b.JPG", "a.png", ".hidden.png", "notes.txt"] {
            std::fs::write(d.join(n), n).unwrap();
        }
        let list = pictures_in(&d);
        assert_eq!(list, [d.join("a.png"), d.join("b.JPG")]);
        assert_eq!(chosen(&list, Some("b.JPG")), Some(1));
        assert_eq!(chosen(&list, Some("gone.png")), Some(0));
        let before = picture_id(&list[0]);
        std::fs::write(&list[0], "longer than it was").unwrap();
        assert!(before != picture_id(&list[0]) && before & (PICTURE | SOLID) == PICTURE);
        let _ = std::fs::remove_dir_all(d);
    }
}
