//! The saved chats: ~/.local/share/taunus/chats.json (the single conversation of earlier versions, chat.json,
//! becomes the first one).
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
    let mut h: History = serde_json::from_value(v.clone()).unwrap_or_default();
    h.retain(|(r, _)| r == "user" || r == "assistant" || r == "tool");
    h
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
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

    pub fn save(&self, dir: &Path) {
        let v = json!({ "current": self.current, "chats": self.saved });
        if taunus_core::paths::write_atomic(
            &dir.join("chats.json"),
            v.to_string().as_bytes(),
            Some(0o600),
        )
        .is_ok()
        {
            let _ = std::fs::remove_file(dir.join("chat.json"));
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
        c.save(&dir);
        assert!(!dir.join("chat.json").exists());
        let mut c = Chats::load(&dir);
        c.delete();
        assert_eq!((c.titles(), c.current), (vec!["second".to_string()], None));
        c.ask("unanswered".into());
        c.pop();
        assert_eq!((c.titles(), c.current), (vec!["second".to_string()], None));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
