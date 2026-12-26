//! What a sound file says about itself.
use lofty::file::{AudioFile, TaggedFileExt};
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

pub fn info(path: &Path) -> Info {
    let file =
        Probe::open(path).ok().and_then(|p| p.guess_file_type().ok()).and_then(|p| p.read().ok());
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
