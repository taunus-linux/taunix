//! The device's ringtones: the built-in Chime and the sound files in DIR, with name and artist
//! from their tags. Apps keep a ringtone by its id; `Player` plays one.
taunus_i18n::load!();
mod chime;
mod player;

pub use player::Player;

use lofty::file::{TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{Accessor, Tag};
use std::path::{Path, PathBuf};

/// Where the image has the sound files (res/ringtones in the repository).
pub const DIR: &str = "/usr/share/taunus/ringtones";
/// Overrides DIR.
pub const ENV: &str = "TAUNUS_RINGTONES";
/// The id of the built-in ringtone.
pub const BUILTIN: &str = "";

/// What libsndfile (pw-play) plays.
const EXTENSIONS: [&str; 6] = ["flac", "mp3", "oga", "ogg", "opus", "wav"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ringtone {
    /// the file name; BUILTIN for the Chime
    pub id: String,
    pub name: String,
    /// empty when the file does not say
    pub artist: String,
    /// None: built in
    pub path: Option<PathBuf>,
}

impl Ringtone {
    /// The Chime; it has no file of its own.
    pub fn builtin() -> Ringtone {
        Ringtone {
            id: BUILTIN.into(),
            name: taunus_i18n::t!("ringtones.chime"),
            artist: "Taunus".into(),
            path: None,
        }
    }
}

fn dir() -> PathBuf {
    std::env::var_os(ENV).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| DIR.into())
}

/// Every ringtone: the Chime first, then the files by name. A folder or file that cannot be read
/// is logged; the Chime is always there.
pub fn all() -> Vec<Ringtone> {
    all_in(&dir())
}

/// The ringtone with this id; the Chime when there is none (any more).
pub fn resolve(id: &str) -> Ringtone {
    resolve_in(&dir(), id)
}

fn all_in(dir: &Path) -> Vec<Ringtone> {
    let mut files = files_in(dir).unwrap_or_else(|e| {
        eprintln!("ringtones: {}: {e}", dir.display());
        Vec::new()
    });
    files.sort_by_cached_key(|r| (r.name.to_lowercase(), r.id.clone()));
    files.insert(0, Ringtone::builtin());
    files
}

/// The ringtone files in `dir`, unsorted. A missing folder has none (PC runs).
fn files_in(dir: &Path) -> std::io::Result<Vec<Ringtone>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(entries
        .filter_map(|entry| entry.map_err(|e| eprintln!("ringtones: {}: {e}", dir.display())).ok())
        .filter_map(|entry| read(&entry.path()))
        .collect())
}

fn resolve_in(dir: &Path, id: &str) -> Ringtone {
    // a plain file name only: ids come from saved files and sockets
    let plain = Path::new(id).file_name().is_some_and(|n| n == id);
    plain.then(|| read(&dir.join(id))).flatten().unwrap_or_else(Ringtone::builtin)
}

/// A ringtone file; None for everything else.
fn read(path: &Path) -> Option<Ringtone> {
    let id = path.file_name()?.to_str()?.to_string();
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if id.starts_with('.') || !EXTENSIONS.contains(&ext.as_str()) || !path.is_file() {
        return None;
    }
    let file = tags(path).map_err(|e| eprintln!("ringtones: {}: {e}", path.display())).ok();
    // the first tag that has it (a file may carry several kinds)
    let tag = |get: fn(&Tag) -> Option<String>| {
        let f = file.as_ref()?;
        f.primary_tag()
            .into_iter()
            .chain(f.tags())
            .find_map(|t| get(t).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
    };
    let name = tag(|t| t.title().map(|s| s.into_owned()))
        .unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
    let artist = tag(|t| t.artist().map(|s| s.into_owned())).unwrap_or_default();
    Some(Ringtone { id, name, artist, path: Some(path.to_path_buf()) })
}

fn tags(path: &Path) -> Result<TaggedFile, lofty::error::FileParseError> {
    // by the content: the extension alone does not tell lofty every kind (.oga)
    Probe::open(path)?.guess_file_type()?.read()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lofty::config::WriteOptions;
    use lofty::tag::{TagExt, TagType};

    fn wav(path: &Path) {
        std::fs::write(path, chime::wav(&[0.0; 480])).unwrap();
    }

    fn tagged(path: &Path, title: &str, artist: &str) {
        wav(path);
        let mut t = Tag::new(TagType::Id3v2);
        t.set_title(title.into());
        t.set_artist(artist.into());
        t.save_to_path(path, WriteOptions::default()).unwrap();
    }

    #[test]
    fn names_and_artists_come_from_the_tags() {
        let d = tempfile::tempdir().unwrap();
        tagged(&d.path().join("z.wav"), "Alpha", "Somebody");
        wav(&d.path().join("plain tone.wav"));
        // the extension lofty does not know: read by content
        tagged(&d.path().join("y.oga"), "Beta", "Other");
        std::fs::write(d.path().join("broken.mp3"), "not audio").unwrap();
        std::fs::write(d.path().join("notes.txt"), "x").unwrap();
        wav(&d.path().join(".hidden.wav"));
        let all = all_in(d.path());
        let seen: Vec<_> =
            all.iter().map(|r| (r.id.as_str(), r.name.as_str(), r.artist.as_str())).collect();
        assert_eq!(
            seen,
            [
                ("", "Chime", "Taunus"),
                ("z.wav", "Alpha", "Somebody"),
                ("y.oga", "Beta", "Other"),
                ("broken.mp3", "broken", ""),
                ("plain tone.wav", "plain tone", "")
            ]
        );
    }

    #[test]
    fn read_errors_are_reported_not_taken_as_empty() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("broken.mp3");
        std::fs::write(&file, "not audio").unwrap();
        assert!(tags(&file).is_err());
        // a file where the folder should be
        assert!(files_in(&file).is_err());
        assert_eq!(files_in(&d.path().join("missing")).unwrap(), []);
        assert_eq!(all_in(&file), [Ringtone::builtin()]);
    }

    #[test]
    fn unknown_ids_are_the_chime() {
        let d = tempfile::tempdir().unwrap();
        let inner = d.path().join("ringtones");
        std::fs::create_dir(&inner).unwrap();
        wav(&inner.join("a.wav"));
        wav(&d.path().join("outside.wav"));
        assert_eq!(resolve_in(&inner, "a.wav").name, "a");
        for id in ["", "gone.wav", "../outside.wav", "/etc/passwd", ".."] {
            assert_eq!(resolve_in(&inner, id), Ringtone::builtin(), "{id:?}");
        }
        assert_eq!(all_in(&d.path().join("missing")), [Ringtone::builtin()]);
    }
}
