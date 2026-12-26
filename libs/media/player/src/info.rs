//! What a sound file says about itself.
use lofty::error::FileParseError;
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{Accessor, Tag};
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct Info {
    /// the file's name when there is no title tag
    pub title: String,
    pub artist: String,
    /// seconds; 0 when the file does not tell
    pub duration: f64,
}

fn read(path: &Path) -> Result<TaggedFile, FileParseError> {
    Probe::open(path)?.guess_file_type()?.read()
}

/// Reads the tags and length of `path`. Never fails: a file that cannot be read is logged and gets
/// its name as title, no artist and no duration.
pub fn info(path: &Path) -> Info {
    let file = read(path).map_err(|e| eprintln!("player: {}: {e}", path.display())).ok();
    let tag = |get: fn(&Tag) -> Option<String>| {
        let f = file.as_ref()?;
        f.primary_tag()
            .into_iter()
            .chain(f.tags())
            .find_map(|t| get(t).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
    };
    Info {
        title: tag(|t| t.title().map(|s| s.into_owned()))
            .unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
        artist: tag(|t| t.artist().map(|s| s.into_owned())).unwrap_or_default(),
        duration: file.as_ref().map_or(0.0, |f| f.properties().duration().as_secs_f64()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_file_is_named_after_itself() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("song.mp3"), "text").unwrap();
        for name in ["song.mp3", "gone.mp3"] {
            let got = info(&d.path().join(name));
            let title = name.strip_suffix(".mp3").unwrap().into();
            assert_eq!(got, Info { title, ..Info::default() });
        }
    }
}
