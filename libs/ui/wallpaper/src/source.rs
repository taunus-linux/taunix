//! What the wallpaper is: Settings' choice (settings.json "wallpaper_mode") of a rendered shape, a
//! plain colour or a picture from ~/Pictures/Backgrounds. Each is named by one id, the "seed"
//! everything else passes around: shapes have small ones (the renderer's seed), a colour has
//! [`SOLID`] set, a picture [`PICTURE`] (a hash of name, time and size, so a replaced file is a new
//! wallpaper).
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
            !hidden
                && p.is_file()
                && matches!(ext.as_deref(), Some("jpg" | "jpeg" | "png" | "webp"))
        })
        .collect();
    list.sort();
    list
}

/// The collection chosen in Settings ("" the Backgrounds folder itself).
pub fn collection(s: &Settings) -> String {
    s.str("wallpaper_collection").unwrap_or("").to_string()
}

/// The pictures of the chosen collection.
pub fn pictures() -> Vec<PathBuf> {
    pictures_in(&taunus_core::paths::collection_dir(&collection(&Settings::load())))
}

pub fn picture_id(path: &Path) -> u64 {
    let meta = std::fs::metadata(path).ok();
    let time = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let name = path.file_name().map(|n| n.as_encoded_bytes()).unwrap_or_default();
    // the same name in two collections is two pictures
    let folder =
        path.parent().and_then(|p| p.file_name()).map(|n| n.as_encoded_bytes()).unwrap_or_default();
    let name = [folder, b"/", name].concat();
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
        .unwrap_or_else(|_| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_micros() as u64 % 1_000_000)
        })
}

fn save(key: &str, value: impl Into<serde_json::Value>) {
    if let Err(e) = Settings::save([(key.to_string(), value.into())]) {
        eprintln!("wallpaper: save {key}: {e}");
    }
}

fn new_shape() -> u64 {
    let seed = random();
    save("wallpaper_seed", seed);
    seed
}

/// The pictures marked in Settings ("wallpaper_pictures", file names); none marked, or none of them
/// left: all.
fn marked(all: Vec<PathBuf>, names: &[String]) -> Vec<PathBuf> {
    let some: Vec<PathBuf> = all
        .iter()
        .filter(|p| names.iter().any(|n| p.file_name().is_some_and(|f| f == n.as_str())))
        .cloned()
        .collect();
    if some.is_empty() {
        all
    } else {
        some
    }
}

pub fn marked_names(s: &Settings) -> Vec<String> {
    let list = s.get("wallpaper_pictures").and_then(|v| v.as_array());
    list.into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// The pictures that take turns.
fn turns(s: &Settings) -> Vec<PathBuf> {
    marked(pictures(), &marked_names(s))
}

/// Minutes between two pictures (0: they do not change by themselves).
pub fn change_every(s: &Settings) -> u64 {
    s.int("wallpaper_every").unwrap_or(5).max(0) as u64
}

pub fn now_minute() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 60)
}

/// A clock set back counts as due, so that a wrong time cannot stop the pictures for good.
fn due(now: u64, since: u64, every: u64) -> bool {
    every > 0 && (now < since || now - since >= every)
}

/// Move on to the next picture if its turn has come (the shell asks every minute).
pub fn rotate_if_due() {
    let s = Settings::load();
    if s.int("wallpaper_mode") == Some(MODE_PICTURES) && turns(&s).len() > 1 {
        let since = s.get("wallpaper_since").and_then(|v| v.as_u64()).unwrap_or(0);
        if due(now_minute(), since, change_every(&s)) {
            new_seed();
        }
    }
}

/// The ids whose cached renders stay: the pictures that take turns, unless there are very many.
pub(crate) fn cache_keepers() -> Vec<u64> {
    let s = Settings::load();
    if s.int("wallpaper_mode") != Some(MODE_PICTURES) {
        return Vec::new();
    }
    let list = turns(&s);
    if list.len() > 30 {
        return Vec::new();
    }
    list.iter().map(|p| picture_id(p)).collect()
}

/// The id of the wallpaper in use now. Pictures chosen but none there: a shape.
pub fn current_seed() -> u64 {
    let s = Settings::load();
    let mode = s.int("wallpaper_mode");
    if mode == Some(MODE_PICTURES) {
        let list = turns(&s);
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
        let list = turns(&s);
        if let Some(i) = chosen(&list, s.str("wallpaper_picture")) {
            let next = &list[(i + 1) % list.len()];
            save(
                "wallpaper_picture",
                next.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            );
            save("wallpaper_since", now_minute());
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
        assert_eq!(marked(list.clone(), &["b.JPG".into()]), [d.join("b.JPG")]);
        assert_eq!(marked(list.clone(), &["gone.png".into()]), list);
        assert!(due(60, 0, 60) && !due(59, 0, 60) && !due(999, 0, 0) && due(5, 10, 60));
        // a collection is a folder: the same name in two of them is two pictures
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/a.png"), "a.png").unwrap();
        assert_ne!(picture_id(&d.join("a.png")), picture_id(&d.join("sub/a.png")));
        let before = picture_id(&list[0]);
        std::fs::write(&list[0], "longer than it was").unwrap();
        assert!(before != picture_id(&list[0]) && before & (PICTURE | SOLID) == PICTURE);
        let _ = std::fs::remove_dir_all(d);
    }
}
