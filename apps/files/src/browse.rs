//! Where the window is, what is selected and what waits to be pasted. No UI here.
use crate::media::{self, List, Media};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use taunus_fs::chooser::{Mode, Request};
use taunus_fs::{Entry, Result, Root};

/// Rows added at a time (every row is a widget).
pub const PAGE: usize = 300;

pub struct Clipboard {
    pub paths: Vec<PathBuf>,
    pub moves: bool,
}

pub struct Browser {
    pub root: Root,
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub shown: usize,
    pub selecting: bool,
    pub selected: BTreeSet<PathBuf>,
    pub clipboard: Option<Clipboard>,
    /// Some: the window is the chooser
    pub request: Option<Request>,
}

/// What a tap on a row means.
#[derive(Debug, PartialEq)]
pub enum Tap {
    /// the window changed (a folder opened, the selection changed)
    Changed,
    /// open: this file is chosen
    Chosen(PathBuf),
    /// save: this name goes into the field
    Name(String),
    Nothing,
    /// a picture or sound to show here
    Show(Media, List),
}

impl Browser {
    pub fn new(root: Root, request: Option<Request>) -> Browser {
        let home = root.path().to_path_buf();
        let start = request
            .as_ref()
            .and_then(|r| r.start.clone())
            .and_then(|s| root.dir(&s).ok())
            .unwrap_or_else(|| home.clone());
        let mut b = Browser {
            root,
            dir: home,
            entries: Vec::new(),
            shown: PAGE,
            selecting: false,
            selected: BTreeSet::new(),
            clipboard: None,
            request,
        };
        if let Err(e) = b.go(&start) {
            eprintln!("taunus-files: {}: {e:?}", start.display());
            b.refresh();
        }
        b
    }

    pub fn mode(&self) -> Option<Mode> {
        self.request.as_ref().map(|r| r.mode)
    }

    fn list(&self, dir: &Path) -> Result<Vec<Entry>> {
        let mut all = self.root.list(dir)?;
        if let Some(r) = &self.request {
            all.retain(|e| e.dir || r.accepts(&e.name));
        }
        Ok(all)
    }

    pub fn go(&mut self, dir: &Path) -> Result<()> {
        let dir = self.root.dir(dir)?;
        self.entries = self.list(&dir)?;
        self.dir = dir;
        self.shown = PAGE;
        // chosen files stay chosen while looking through other folders
        if self.mode() != Some(Mode::OpenMany) {
            self.selected.clear();
        }
        self.selecting = false;
        Ok(())
    }

    /// Read the folder again (after a change). A folder that is gone gives way to the nearest one
    /// above it.
    pub fn refresh(&mut self) {
        loop {
            match self.list(&self.dir) {
                Ok(all) => break self.entries = all,
                Err(_) if self.can_up() => {
                    self.dir.pop();
                }
                Err(_) => break self.entries.clear(),
            }
        }
        self.selected.retain(|p| p.symlink_metadata().is_ok());
    }

    /// Whether others changed the folder (a screenshot, a download); reads it again then.
    pub fn changed(&mut self) -> bool {
        let same = self.list(&self.dir).is_ok_and(|now| now == self.entries);
        if !same {
            self.refresh();
        }
        !same
    }

    pub fn can_up(&self) -> bool {
        self.dir != self.root.path()
    }

    pub fn up(&mut self) -> Result<()> {
        match self.dir.parent().map(Path::to_path_buf) {
            Some(p) if self.can_up() => self.go(&p),
            _ => Ok(()),
        }
    }

    fn toggle(&mut self, path: PathBuf) {
        if !self.selected.remove(&path) {
            self.selected.insert(path);
        }
    }

    pub fn tap(&mut self, row: usize) -> Result<Tap> {
        let Some(e) = self.entries.get(row).cloned() else { return Ok(Tap::Nothing) };
        if self.selecting {
            self.toggle(e.path);
            return Ok(Tap::Changed);
        }
        if e.dir {
            self.go(&e.path)?;
            return Ok(Tap::Changed);
        }
        Ok(match self.mode() {
            None => self.tap_managed(e),
            // a link leading out is not handed to anyone
            Some(_) if e.closed => Tap::Nothing,
            Some(Mode::Open) => Tap::Chosen(e.path),
            Some(Mode::OpenMany) => {
                self.toggle(e.path);
                Tap::Changed
            }
            Some(Mode::Save) => Tap::Name(e.name),
            Some(Mode::Folder) => Tap::Nothing,
        })
    }

    /// A file tapped in the file manager: pictures and music are shown, others start a selection.
    fn tap_managed(&mut self, e: Entry) -> Tap {
        // long press selects what would be shown
        match media::kind(&e.path).filter(|_| !e.closed) {
            Some(kind) => Tap::Show(kind, List::around(&self.entries, &e.path)),
            None => {
                self.selecting = true;
                self.selected.insert(e.path);
                Tap::Changed
            }
        }
    }

    /// Long press: start selecting with this one.
    pub fn hold(&mut self, row: usize) {
        if let (None, Some(e)) = (&self.request, self.entries.get(row)) {
            let path = e.path.clone();
            self.selecting = true;
            self.selected.insert(path);
        }
    }

    pub fn toggle_selecting(&mut self) {
        self.selecting = !self.selecting;
        self.selected.clear();
    }

    pub fn select_all(&mut self) {
        let all: BTreeSet<PathBuf> = self.entries.iter().map(|e| e.path.clone()).collect();
        self.selected = if self.selected == all { BTreeSet::new() } else { all };
    }

    /// Copy or move the selection: it waits until the destination is open.
    pub fn take(&mut self, moves: bool) {
        if !self.selected.is_empty() {
            self.clipboard =
                Some(Clipboard { paths: self.selected.iter().cloned().collect(), moves });
            self.selecting = false;
            self.selected.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, Root) {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("docs")).unwrap();
        std::fs::write(d.path().join("a.png"), "").unwrap();
        std::fs::write(d.path().join("b.txt"), "").unwrap();
        let r = Root::new(d.path()).unwrap();
        (d, r)
    }

    #[test]
    fn manage() {
        let (_d, r) = home();
        let mut b = Browser::new(r.clone(), None);
        assert!(!b.can_up() && b.up().is_ok());
        assert_eq!(b.tap(0).unwrap(), Tap::Changed);
        assert!(b.dir.ends_with("docs") && b.can_up());
        b.up().unwrap();
        // a picture is shown
        assert!(matches!(b.tap(1).unwrap(), Tap::Show(Media::Picture, _)));
        // another file starts the selection
        b.tap(2).unwrap();
        assert!(b.selecting && b.selected.len() == 1);
        b.tap(1).unwrap();
        b.take(true);
        assert!(
            !b.selecting && b.clipboard.as_ref().is_some_and(|c| c.moves && c.paths.len() == 2)
        );
        // a vanished folder
        b.go(&r.path().join("docs")).unwrap();
        std::fs::remove_dir(&b.dir).unwrap();
        b.refresh();
        assert_eq!(b.dir, r.path());
    }

    #[test]
    fn notices_what_others_write() {
        let (d, r) = home();
        let mut b = Browser::new(r, None);
        assert!(!b.changed());
        std::fs::write(d.path().join("shot.png"), "").unwrap();
        assert!(b.changed() && b.entries.len() == 4);
        // written bit by bit: the size follows
        std::fs::write(d.path().join("shot.png"), "data").unwrap();
        assert!(b.changed() && !b.changed());
    }

    #[test]
    fn chooser() {
        let (_d, r) = home();
        let ask = |mode| {
            Some(Request {
                mode,
                extensions: vec!["png".into()],
                start: Some("/".into()),
                ..Default::default()
            })
        };
        let mut b = Browser::new(r.clone(), ask(Mode::Open));
        // a start outside the home is ignored; other kinds of file are not offered
        assert_eq!(b.dir, r.path());
        assert_eq!(b.entries.len(), 2);
        assert_eq!(b.tap(1).unwrap(), Tap::Chosen(r.path().join("a.png")));
        let mut b = Browser::new(r.clone(), ask(Mode::OpenMany));
        b.tap(1).unwrap();
        b.tap(0).unwrap();
        assert_eq!(b.selected.len(), 1);
        assert_eq!(
            Browser::new(r.clone(), ask(Mode::Save)).tap(1).unwrap(),
            Tap::Name("a.png".into())
        );
        assert_eq!(Browser::new(r, ask(Mode::Folder)).tap(1).unwrap(), Tap::Nothing);
    }
}
