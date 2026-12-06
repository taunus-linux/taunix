//! What the assistant did on the way to an answer, as rows above it in the bubble: its reasoning ("Thinking…",
//! then "Thought for 4 s", opens to the text) and each tool it used ("Searching the web: …", opens to what it was
//! asked and what it gave back).
use crate::Step;
use serde_json::Value;
use std::time::Instant;
use taunus_i18n::t;

/// What an opened row shows, at most this many characters: the reasoning's end, a tool result's start.
const DETAIL_MAX: usize = 1500;

#[derive(Default)]
pub struct Steps {
    list: Vec<Step>,
    think_from: Option<Instant>,
    reasoning: String,
}

impl Steps {
    pub fn thinking(&mut self, piece: &str) {
        if self.think_from.is_none() {
            self.settle();
            self.think_from = Some(Instant::now());
            self.reasoning.clear();
            self.list.push(Step { kind: "think".into(), text: t!("chat.thinking").into(), ..Default::default() });
        }
        self.reasoning.push_str(piece);
        if let Some(s) = self.list.last_mut() {
            s.detail = tail(self.reasoning.trim(), DETAIL_MAX).into();
        }
    }

    pub fn tool(&mut self, name: &str, input: &Value) {
        self.settle();
        let (kind, text) = label(name, input);
        self.list.push(Step { kind: kind.into(), text: text.into(), detail: args(input).into(), ..Default::default() });
    }

    /// The running tool's result (as the model got it).
    pub fn tool_done(&mut self, result: &str, failed: bool) {
        if let Some(s) = self.list.iter_mut().rev().find(|s| s.kind != "think" && !s.done) {
            let mut d = s.detail.to_string();
            if !d.is_empty() {
                d.push_str("\n\n");
            }
            d.push_str("→ ");
            d.push_str(&head(result.trim(), DETAIL_MAX));
            s.detail = d.into();
            s.done = true;
            s.failed = failed;
        }
    }

    /// The answer is coming (or done): whatever ran before has finished.
    pub fn settle(&mut self) {
        if let Some(from) = self.think_from.take() {
            if let Some(s) = self.list.iter_mut().rev().find(|s| s.kind == "think" && !s.done) {
                s.text = t!("chat.thought-for", from.elapsed().as_secs().max(1)).into();
            }
        }
        for s in &mut self.list {
            s.done = true;
        }
    }

    pub fn rows(&self) -> Vec<Step> {
        self.list.clone()
    }
}

fn head(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// A tool's input, one `key: value` per line.
fn args(input: &Value) -> String {
    input
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| format!("{k}: {}", v.as_str().map_or_else(|| v.to_string(), str::to_string)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn tail(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut start = s.len() - max;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &s[start..])
}

/// The icon kind and the words for a tool call.
pub fn label(name: &str, input: &Value) -> (&'static str, String) {
    let s = |k: &str| input[k].as_str().unwrap_or("").to_string();
    match name {
        "web_search" => ("search", t!("chat.searching", s("query"))),
        "calendar_events" => ("calendar", t!("chat.tool-calendar")),
        "set_timer" => ("timer", t!("chat.tool-timer")),
        "cancel_timer" => ("timer", t!("chat.tool-cancel-timer")),
        "start_stopwatch" => ("timer", t!("chat.tool-stopwatch")),
        "set_alarm" => ("alarm", t!("chat.tool-alarm")),
        "home_devices" => ("home", t!("chat.tool-home-devices")),
        "home_action" => ("home", t!("chat.tool-home-action")),
        _ => ("skill", skill_label(name, input)),
    }
}

/// `weather__forecast {"place":"Berlin"}` → "Weather · forecast · Berlin"
fn skill_label(name: &str, input: &Value) -> String {
    let (skill, tool) = name.split_once("__").unwrap_or(("", name));
    let mut parts: Vec<String> = Vec::new();
    if !skill.is_empty() {
        let mut c = skill.chars();
        parts.push(c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default());
    }
    parts.push(tool.replace('_', " "));
    let args: Vec<String> = input
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, v)| match v {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect();
    if !args.is_empty() {
        parts.push(args.join(", "));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn skill_words() {
        assert_eq!(skill_label("weather__forecast", &json!({"place": "Berlin"})), "Weather · forecast · Berlin");
        assert_eq!(skill_label("lookup", &json!({})), "lookup");
        assert_eq!(label("set_timer", &json!({"seconds": 60})).0, "timer");
    }

    #[test]
    fn reasoning_then_tool_then_answer() {
        let mut s = Steps::default();
        s.thinking("Let me ");
        s.thinking("check.");
        assert_eq!(s.rows().len(), 1);
        assert!(!s.rows()[0].done && s.rows()[0].detail == "Let me check.");
        s.tool("web_search", &json!({"query": "rust"}));
        let r = s.rows();
        assert!(r[0].done && !r[1].done && r[1].kind == "search" && r[1].detail == "query: rust");
        s.tool_done("error: offline", true);
        let r = s.rows();
        assert!(r[1].done && r[1].failed && r[1].detail == "query: rust\n\n→ error: offline");
        s.settle();
        assert!(s.rows().iter().all(|s| s.done));
        assert!(tail(&"é".repeat(2000), 10).starts_with('…'));
    }
}
