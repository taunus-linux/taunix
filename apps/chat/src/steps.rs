//! What the assistant did on the way to an answer, as rows above it: its reasoning ("Thinking…", then "Thought for
//! 4 s") and the tools it used ("Setting a timer", then "Timer set"). The rows are the device's own account, not the
//! model's: a tool counts as done only when its result came back without an error. Calls of one tool that ended the
//! same way share a row ("Set 2 timers"). A row opens to what was asked and what came back.
use crate::Step;
use serde_json::{json, Value};
use std::time::Instant;
use taunus_i18n::t;

/// What an opened row shows, at most this many characters: the reasoning's end, a tool result's start.
const DETAIL_MAX: usize = 1500;

enum Entry {
    Think { text: String, reasoning: String, done: bool },
    Tool(Call),
}

struct Call {
    name: String,
    input: Value,
    /// what came back and whether it failed; None: still running
    result: Option<(String, bool)>,
}

#[derive(Default)]
pub struct Steps {
    list: Vec<Entry>,
    think_from: Option<Instant>,
}

impl Steps {
    pub fn thinking(&mut self, piece: &str) {
        if self.think_from.is_none() {
            self.think_from = Some(Instant::now());
            self.list.push(Entry::Think {
                text: t!("chat.thinking"),
                reasoning: String::new(),
                done: false,
            });
        }
        if let Some(Entry::Think { reasoning, .. }) =
            self.list.iter_mut().rev().find(|e| matches!(e, Entry::Think { .. }))
        {
            reasoning.push_str(piece);
        }
    }

    pub fn tool(&mut self, name: &str, input: &Value) {
        self.settle();
        self.list.push(Entry::Tool(Call { name: name.into(), input: input.clone(), result: None }));
    }

    /// The running tool's result (as the model got it).
    pub fn tool_done(&mut self, result: &str, failed: bool) {
        let running = self.list.iter_mut().find_map(|e| match e {
            Entry::Tool(c) if c.result.is_none() => Some(c),
            _ => None,
        });
        if let Some(c) = running {
            c.result = Some((head(result.trim(), DETAIL_MAX), failed));
        }
    }

    /// The answer is coming: the reasoning is over.
    pub fn settle(&mut self) {
        let Some(from) = self.think_from.take() else { return };
        for e in &mut self.list {
            if let Entry::Think { text, done, .. } = e {
                if !*done {
                    *text = t!("chat.thought-for", from.elapsed().as_secs().max(1));
                    *done = true;
                }
            }
        }
    }

    /// Nothing more will come: a tool without a result did not report success.
    pub fn finish(&mut self) {
        self.settle();
        for e in &mut self.list {
            if let Entry::Tool(c) = e {
                c.result.get_or_insert_with(|| (String::new(), true));
            }
        }
    }

    /// The tool calls that ended, to keep with the chat.
    pub fn records(&self) -> Vec<String> {
        self.list
            .iter()
            .filter_map(|e| match e {
                Entry::Tool(Call { name, input, result: Some((result, failed)) }) => Some(
                    json!({"name": name, "input": input, "result": result, "failed": failed})
                        .to_string(),
                ),
                _ => None,
            })
            .collect()
    }

    /// A call kept by `records`.
    pub fn restore(&mut self, record: &str) {
        let Ok(v) = serde_json::from_str::<Value>(record) else { return };
        let result = (v["result"].as_str().unwrap_or("").to_string(), v["failed"] != false);
        self.list.push(Entry::Tool(Call {
            name: v["name"].as_str().unwrap_or("").into(),
            input: v["input"].clone(),
            result: Some(result),
        }));
    }

    pub fn rows(&self) -> Vec<Step> {
        let mut rows = Vec::new();
        let mut shown: Vec<(&str, Option<bool>)> = Vec::new();
        for e in &self.list {
            match e {
                Entry::Think { text, reasoning, done } => rows.push(Step {
                    kind: "think".into(),
                    text: text.into(),
                    done: *done,
                    failed: false,
                    detail: tail(reasoning.trim(), DETAIL_MAX).into(),
                }),
                Entry::Tool(c) => {
                    let key = (c.name.as_str(), c.result.as_ref().map(|r| r.1));
                    if !shown.contains(&key) {
                        shown.push(key);
                        rows.push(self.group(key));
                    }
                }
            }
        }
        rows
    }

    /// The one row of all calls of a tool that stand like `key.1` (running, done, failed).
    fn group(&self, key: (&str, Option<bool>)) -> Step {
        let calls: Vec<&Call> = self
            .list
            .iter()
            .filter_map(|e| match e {
                Entry::Tool(c) if (c.name.as_str(), c.result.as_ref().map(|r| r.1)) == key => {
                    Some(c)
                }
                _ => None,
            })
            .collect();
        let detail = calls
            .iter()
            .map(|c| {
                let mut d = args(&c.input);
                if let Some((result, _)) = c.result.as_ref().filter(|r| !r.0.is_empty()) {
                    if !d.is_empty() {
                        d.push('\n');
                    }
                    d.push_str("→ ");
                    d.push_str(result);
                }
                d
            })
            .filter(|d| !d.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        Step {
            kind: kind(key.0).into(),
            text: words(key.0, &calls[0].input, key.1, calls.len()).into(),
            done: key.1.is_some(),
            failed: key.1 == Some(true),
            detail: detail.into(),
        }
    }
}

/// The icon of a tool's row.
fn kind(name: &str) -> &'static str {
    match name {
        "web_search" => "search",
        "calendar_events" => "calendar",
        "set_timer" | "cancel_timer" | "start_stopwatch" => "timer",
        "set_alarm" => "alarm",
        "home_devices" | "home_action" => "home",
        _ => "skill",
    }
}

/// A tool's row: what runs (`failed` None), what was done (`count` times), or what did not work.
fn words(name: &str, input: &Value, failed: Option<bool>, count: usize) -> String {
    let query = input["query"].as_str().unwrap_or("");
    // every t! spelled out (the language check reads them): running, done once, done `count` times, failed
    macro_rules! say {
        ($run:expr, $done:expr, $many:expr, $fail:expr) => {
            match failed {
                None => $run,
                Some(false) if count == 1 => $done,
                Some(false) => $many,
                Some(true) => $fail,
            }
        };
    }
    match name {
        "web_search" => say!(
            t!("chat.searching", query),
            t!("chat.done-search", query),
            t!("chat.many-search", count),
            t!("chat.failed-search")
        ),
        "calendar_events" => say!(
            t!("chat.tool-calendar"),
            t!("chat.done-calendar"),
            t!("chat.many-calendar", count),
            t!("chat.failed-calendar")
        ),
        "set_timer" => say!(
            t!("chat.tool-timer"),
            t!("chat.done-timer"),
            t!("chat.many-timer", count),
            t!("chat.failed-timer")
        ),
        "cancel_timer" => say!(
            t!("chat.tool-cancel-timer"),
            t!("chat.done-cancel-timer"),
            t!("chat.many-cancel-timer", count),
            t!("chat.failed-cancel-timer")
        ),
        "start_stopwatch" => say!(
            t!("chat.tool-stopwatch"),
            t!("chat.done-stopwatch"),
            t!("chat.many-stopwatch", count),
            t!("chat.failed-stopwatch")
        ),
        "set_alarm" => say!(
            t!("chat.tool-alarm"),
            t!("chat.done-alarm"),
            t!("chat.many-alarm", count),
            t!("chat.failed-alarm")
        ),
        "home_devices" => say!(
            t!("chat.tool-home-devices"),
            t!("chat.done-home-devices"),
            t!("chat.many-home-devices", count),
            t!("chat.failed-home-devices")
        ),
        "home_action" => say!(
            t!("chat.tool-home-action"),
            t!("chat.done-home-action"),
            t!("chat.many-home-action", count),
            t!("chat.failed-home-action")
        ),
        _ => {
            let label = skill_label(name, input);
            match failed {
                Some(true) => t!("chat.failed-skill", label),
                _ if count > 1 => t!("chat.many-skill", label, count),
                _ => label,
            }
        }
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

    fn texts(s: &Steps) -> Vec<(String, bool, bool)> {
        s.rows().iter().map(|r| (r.text.to_string(), r.done, r.failed)).collect()
    }

    #[test]
    fn skill_words() {
        assert_eq!(
            skill_label("weather__forecast", &json!({"place": "Berlin"})),
            "Weather · forecast · Berlin"
        );
        assert_eq!(skill_label("lookup", &json!({})), "lookup");
        assert_eq!(kind("set_timer"), "timer");
    }

    #[test]
    fn done_only_with_a_result_and_grouped() {
        let mut s = Steps::default();
        s.thinking("Let me check.");
        s.tool("set_timer", &json!({"seconds": 60}));
        // answer text arriving does not make the tool done
        s.settle();
        assert!(!s.rows()[1].done);
        s.tool_done("ok", false);
        s.tool("set_timer", &json!({"seconds": 120}));
        assert_eq!(texts(&s).len(), 3);
        s.tool_done("ok", false);
        let r = s.rows();
        assert_eq!((r.len(), r[1].done, r[1].failed), (2, true, false));
        assert!(r[1].detail.contains("seconds: 60") && r[1].detail.contains("seconds: 120"));
        s.tool("set_alarm", &json!({}));
        s.finish();
        assert_eq!(s.rows()[2].failed, true);

        let mut again = Steps::default();
        s.records().iter().for_each(|r| again.restore(r));
        assert_eq!(texts(&again), texts(&s)[1..]);
        assert!(tail(&"é".repeat(2000), 10).starts_with('…'));
    }
}
