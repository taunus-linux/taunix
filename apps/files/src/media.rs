//! Which files Files shows or plays itself, and the others of the same kind beside one.
use std::path::{Path, PathBuf};
use taunus_fs::Entry;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Media {
    Picture,
    Sound,
}

const PICTURES: [&str; 6] = ["bmp", "gif", "jpeg", "jpg", "png", "webp"];

pub fn kind(path: &Path) -> Option<Media> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if PICTURES.contains(&ext.as_str()) {
        Some(Media::Picture)
    } else {
        taunus_player::EXTENSIONS.contains(&ext.as_str()).then_some(Media::Sound)
    }
}

/// The files of one kind in a folder's order, and where in it we are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub files: Vec<PathBuf>,
    pub at: usize,
}

impl List {
    pub fn around(entries: &[Entry], path: &Path) -> List {
        let want = kind(path);
        let files: Vec<PathBuf> = entries
            .iter()
            .filter(|e| !e.dir && !e.closed && kind(&e.path) == want)
            .map(|e| e.path.clone())
            .collect();
        let at = files.iter().position(|f| f == path).unwrap_or(0);
        List { files, at }
    }

    pub fn current(&self) -> Option<&Path> {
        self.files.get(self.at).map(PathBuf::as_path)
    }

    /// One further (1) or back (-1); false at an end.
    pub fn step(&mut self, by: i32) -> bool {
        let to = self.at as i64 + i64::from(by);
        let ok = to >= 0 && (to as usize) < self.files.len();
        if ok {
            self.at = to as usize;
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind(Path::new("a.JPG")), Some(Media::Picture));
        assert_eq!(kind(Path::new("a.mp3")), Some(Media::Sound));
        assert_eq!(kind(Path::new("a.txt")), None);
        assert_eq!(kind(Path::new("jpg")), None);
    }
}
