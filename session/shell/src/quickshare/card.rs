//! One transfer and what its card (share.slint) shows.
use crate::ShareInfo;
use slint::{SharedString, VecModel};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use taunus_i18n::t;
use zbus::zvariant::OwnedObjectPath;

/// File names on the card; the rest are counted.
const LISTED: usize = 3;
/// Characters of a file name that fit its row.
const NAME: usize = 28;

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Asking,
    Receiving { done: u64 },
    Saved,
    Failed(Problem),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// nobody answered in time
    Timeout,
    NoSpace(String),
    /// the phone called it off
    Cancelled,
    /// `ldropd` is gone
    Stopped,
    /// anything else, in `ldropd`'s words
    Other(String),
}

impl Problem {
    /// From the transfer's final `State` and `Error`. None: ended on purpose here, nothing to tell.
    pub fn of(state: &str, error: &str) -> Option<Problem> {
        match (state, error) {
            ("rejected", "") | ("cancelled", "cancelled on this device") => None,
            (_, "no answer before the deadline") => Some(Problem::Timeout),
            (_, e) if e.starts_with("not enough free space") => {
                Some(Problem::NoSpace(e.to_string()))
            }
            ("cancelled", _) => Some(Problem::Cancelled),
            (_, e) => Some(Problem::Other(e.to_string())),
        }
    }

    /// What happened, and the details if there are any.
    fn text(&self) -> (String, String) {
        match self {
            Problem::Timeout => (t!("share.timeout"), String::new()),
            Problem::NoSpace(e) => (t!("share.no-space"), e.clone()),
            Problem::Cancelled => (t!("share.cancelled"), String::new()),
            Problem::Stopped => (t!("share.stopped"), String::new()),
            Problem::Other(e) => (t!("share.failed"), e.clone()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Share {
    pub transfer: OwnedObjectPath,
    pub phase: Phase,
    pub from: String,
    pub pin: String,
    pub files: Vec<String>,
    pub bytes: u64,
    pub folder: PathBuf,
}

/// Text from the other device or from an error: one line, not endless.
pub fn clean(s: &str) -> String {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_control()).collect();
    match chars.len() {
        ..=160 => chars.into_iter().collect(),
        n => chars[..149].iter().chain(&['…']).chain(&chars[n - 10..]).collect(),
    }
}

/// A long name loses its middle, not its ending: that says what kind of file it is.
fn short(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= NAME {
        return name.to_string();
    }
    let (head, tail) = (&chars[..NAME - 11], &chars[chars.len() - 10..]);
    head.iter().chain(&['…']).chain(tail).collect()
}

/// "Pictures › Backgrounds" for a folder in the home.
fn shown(folder: &Path, home: &Path) -> String {
    match folder.strip_prefix(home) {
        Ok(below) if !below.as_os_str().is_empty() => below.to_string_lossy().replace('/', " › "),
        _ => folder.to_string_lossy().into_owned(),
    }
}

impl Share {
    pub fn view(&self) -> ShareInfo {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let folder = shown(&self.folder, &home);
        let list = |v: Vec<SharedString>| Rc::new(VecModel::from(v)).into();
        let more = self.files.len().saturating_sub(LISTED);
        let size = taunus_fs::size(self.bytes);
        // phase as share.slint counts them
        let (phase, heading, status, detail, progress) = match &self.phase {
            Phase::Asking => (0, t!("share.wants", self.from), String::new(), String::new(), 0.0),
            Phase::Receiving { done } => {
                let part = *done as f64 / self.bytes.max(1) as f64;
                (
                    1,
                    t!("share.receiving", self.from),
                    t!("share.of", taunus_fs::size(*done), size),
                    String::new(),
                    part.min(1.0) as f32,
                )
            }
            Phase::Saved => {
                (2, t!("share.received", self.from), t!("share.saved", folder), String::new(), 1.0)
            }
            Phase::Failed(problem) => {
                let (status, detail) = problem.text();
                (3, t!("share.nothing", self.from), status, detail, 0.0)
            }
        };
        ShareInfo {
            phase,
            heading: heading.into(),
            pin: list(self.pin.chars().map(|c| c.to_string().into()).collect()),
            files: list(self.files.iter().take(LISTED).map(|f| short(f).into()).collect()),
            more: if more > 0 { t!("share.more", more).into() } else { SharedString::new() },
            size: size.into(),
            folder: folder.into(),
            status: status.into(),
            detail: detail.into(),
            progress,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_card_shows() {
        let home = Path::new("/home/pad");
        assert_eq!(
            shown(Path::new("/home/pad/Pictures/Backgrounds"), home),
            "Pictures › Backgrounds"
        );
        assert_eq!(shown(Path::new("/home/pad"), home), "/home/pad");
        assert_eq!(shown(Path::new("/media/x"), home), "/media/x");
        assert_eq!(clean("a\nPIN 0000\u{7}"), "aPIN 0000");
        assert_eq!(clean(&"x".repeat(200)).chars().count(), 160);
        assert_eq!(short("notes.pdf"), "notes.pdf");
        assert_eq!(
            short("IMG_20261205_184233_beach_sunset_edited.jpg"),
            "IMG_20261205_1842…edited.jpg"
        );
    }

    #[test]
    fn how_it_ended() {
        assert_eq!(Problem::of("rejected", ""), None);
        assert_eq!(Problem::of("cancelled", "cancelled on this device"), None);
        assert_eq!(Problem::of("cancelled", "cancelled by the sender"), Some(Problem::Cancelled));
        assert_eq!(
            Problem::of("rejected", "no answer before the deadline"),
            Some(Problem::Timeout)
        );
        assert!(matches!(
            Problem::of("rejected", "not enough free space in /x"),
            Some(Problem::NoSpace(_))
        ));
        assert_eq!(
            Problem::of("failed", "connection reset"),
            Some(Problem::Other("connection reset".into()))
        );
    }
}
