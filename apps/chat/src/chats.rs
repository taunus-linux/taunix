//! The saved chats: ~/.local/share/taunus/chats.json (the single conversation of earlier versions,
//! chat.json, becomes the first one).
use serde_json::{json, Value};
use std::path::Path;

/// The oldest chats beyond this are dropped.
const KEEP: usize = 50;
const TITLE_MAX: usize = 60;

pub type History = Vec<(String, String)>;

#[derive(Default)]
pub struct Chats {
    /// newest first; none of them is empty
    saved: Vec<History>,
    /// the open one; None: a new chat nothing was asked in yet
    pub current: Option<usize>,
}

fn history(v: &Value) -> History {
    let mut h: History = serde_json::from_value(v.clone()).unwrap_or_else(|e| {
        eprintln!("taunus-chat: unreadable saved chat, left out: {e}");
        History::new()
    });
    h.retain(|(r, _)| r == "user" || r == "assistant" || r == "tool");
    h
}

/// None: there is no such file. Err: it is there but cannot be read.
fn try_read(path: &Path) -> Result<Option<Value>, String> {
    let fail = |e: String| format!("{}: {e}", path.display());
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(fail(e.to_string())),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|e| fail(e.to_string()))
}

fn read(path: &Path) -> Option<Value> {
    try_read(path).unwrap_or_else(|e| {
        eprintln!("taunus-chat: {e}");
        if let Err(e) = taunus_core::paths::set_aside(path) {
            eprintln!("taunus-chat: {}: not set aside: {e}", path.display());
        }
        None
    })
}

impl Chats {
    pub fn load(dir: &Path) -> Chats {
        let (saved, current) = match read(&dir.join("chats.json")) {
            Some(v) => (
                v["chats"].as_array().map(|a| a.iter().map(history).collect()).unwrap_or_default(),
                v["current"].as_u64(),
            ),
            None => (
                read(&dir.join("chat.json")).map(|v| vec![history(&v)]).unwrap_or_default(),
                Some(0),
            ),
        };
        let mut c = Chats { saved, current: current.map(|i| i as usize) };
        c.saved.retain(|h| !h.is_empty());
        c.current = c.current.filter(|&i| i < c.saved.len());
        c
    }

    /// The old chat.json goes only once chats.json is written.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let v = json!({ "current": self.current, "chats": self.saved });
        let path = dir.join("chats.json");
        taunus_core::paths::write_atomic(&path, v.to_string().as_bytes(), Some(0o600))?;
        match std::fs::remove_file(dir.join("chat.json")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The open chat's messages.
    pub fn history(&self) -> &[(String, String)] {
        self.current.map(|i| self.saved[i].as_slice()).unwrap_or_default()
    }

    /// Add to the open chat.
    pub fn push(&mut self, role: &str, text: String) {
        if let Some(i) = self.current {
            self.saved[i].push((role.into(), text));
        }
    }

    /// A question was asked: its chat moves to the top.
    pub fn ask(&mut self, text: String) {
        let mut h = match self.current.take() {
            Some(i) => self.saved.remove(i),
            None => History::new(),
        };
        h.push(("user".into(), text));
        self.saved.insert(0, h);
        self.saved.truncate(KEEP);
        self.current = Some(0);
    }

    /// Take back the last question (it got no answer).
    pub fn pop(&mut self) {
        if let Some(i) = self.current {
            self.saved[i].pop();
            if self.saved[i].is_empty() {
                self.delete();
            }
        }
    }

    pub fn start_new(&mut self) {
        self.current = None;
    }

    pub fn open(&mut self, i: usize) {
        if i < self.saved.len() {
            self.current = Some(i);
        }
    }

    pub fn delete(&mut self) {
        if let Some(i) = self.current.take() {
            self.saved.remove(i);
        }
    }

    /// Each chat's first question, as its name.
    pub fn titles(&self) -> Vec<String> {
        self.saved.iter().map(|h| title(h)).collect()
    }
}

pub fn title(h: &[(String, String)]) -> String {
    let first = h.iter().find(|(r, _)| r == "user").or_else(|| h.first());
    let line =
        first.map(|(_, t)| t.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    match line.char_indices().nth(TITLE_MAX) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_switching_and_deleting() {
        let dir = std::env::temp_dir().join(format!("taunus-chats-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chat.json"), r#"[["user","old one"],["assistant","yes"]]"#)
            .unwrap();
        let mut c = Chats::load(&dir);
        assert_eq!((c.titles(), c.current), (vec!["old one".to_string()], Some(0)));
        c.start_new();
        assert!(c.history().is_empty());
        c.ask("second".into());
        c.push("assistant", "ok".into());
        assert_eq!(c.titles(), ["second", "old one"]);
        c.open(1);
        c.ask("more".into());
        assert_eq!(
            (c.titles(), c.current),
            (vec!["old one".to_string(), "second".to_string()], Some(0))
        );
        c.save(&dir).unwrap();
        assert!(!dir.join("chat.json").exists());
        let mut c = Chats::load(&dir);
        c.delete();
        assert_eq!((c.titles(), c.current), (vec!["second".to_string()], None));
        c.ask("unanswered".into());
        c.pop();
        assert_eq!((c.titles(), c.current), (vec!["second".to_string()], None));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("taunus-chats-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("chats.json"), "{broken").unwrap();
        Chats::load(&dir).save(&dir).unwrap();
        assert_eq!(std::fs::read(dir.join("chats.json.broken")).unwrap(), b"{broken");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failures_are_reported() {
        let dir = std::env::temp_dir().join(format!("taunus-chats-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(try_read(&dir.join("chats.json")).unwrap().is_none());
        std::fs::write(dir.join("chats.json"), "{broken").unwrap();
        assert!(try_read(&dir.join("chats.json")).unwrap_err().contains("chats.json"));
        // a folder that cannot be written to (it is a file): the old chat stays
        std::fs::write(dir.join("chat.json"), "[]").unwrap();
        std::fs::write(dir.join("file"), "").unwrap();
        assert!(Chats::default().save(&dir.join("file")).is_err());
        assert!(dir.join("chat.json").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
