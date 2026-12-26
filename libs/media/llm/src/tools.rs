//! The skills' tools for the local model (docs/SKILLS.md): llama-server (`--jinja`) takes
//! OpenAI-style `tools` and streams the calls the model makes; they run through taunus-skillsd,
//! their results go back, and the model answers. The tools are fetched once when the server starts,
//! so every request starts the same way (the processed prompt, saved per model, stays valid). The
//! context is small (CONTEXT): results are cut short.
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use taunus_skills_api::{client, honest};

/// Tool calls per question.
const MAX_CALLS: usize = 6;
/// Requests per question: a model that goes on calling tools after being told to answer is given
/// up on.
const MAX_ROUNDS: usize = MAX_CALLS + 2;
/// Highest number of calls taken from one answer's stream.
const MAX_STREAMED: usize = 32;
/// Of one result, for the model (~500 tokens).
const MAX_RESULT: usize = 2000;

#[derive(Debug, Default, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// The installed skills' tools; none when taunus-skillsd is not running.
pub fn skills() -> Vec<Value> {
    client::tools().iter().map(client::openai).collect()
}

/// The system prompt, with the rule for tool results when there are tools.
pub fn system(base: &str, tools: &[Value]) -> String {
    if tools.is_empty() {
        base.to_string()
    } else {
        format!(
            "{base} Use a tool when it can answer. {} {}",
            taunus_skills_api::honest::ACT_FIRST,
            client::RESULTS_ARE_DATA
        )
    }
}

/// The conversation for llama-server. A `tool` message is a kept call (JSON
/// `{name, input, result}`): earlier calls stay visible, or the model learns that saying "done" is
/// enough.
pub fn history(messages: &[(String, String)]) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, (role, content)) in messages.iter().enumerate() {
        if role != "tool" {
            out.push(json!({"role": role, "content": content}));
            continue;
        }
        let r = match serde_json::from_str::<Value>(content) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("model: leaving out an unreadable tool call from the history: {e}");
                continue;
            }
        };
        let id = format!("kept{i}");
        let function = json!({"name": r["name"], "arguments": r["input"].to_string()});
        let call = json!({"id": id, "type": "function", "function": function});
        out.push(json!({"role": "assistant", "content": "", "tool_calls": [call]}));
        let result = cut(r["result"].as_str().unwrap_or("").to_string());
        out.push(json!({"role": "tool", "tool_call_id": id, "content": result}));
    }
    out
}

/// Adds a stream's `delta.tool_calls` pieces: the first piece of a call has its id and name, the
/// arguments come in parts.
pub fn assemble(calls: &mut Vec<Call>, delta: &[Value]) {
    for d in delta {
        let i = d["index"].as_u64().unwrap_or(calls.len().saturating_sub(1) as u64) as usize;
        if i >= MAX_STREAMED {
            eprintln!("model server: ignoring tool call number {i}");
            continue;
        }
        while calls.len() <= i {
            calls.push(Call::default());
        }
        let c = &mut calls[i];
        if let Some(id) = d["id"].as_str() {
            c.id = id.to_string();
        }
        if let Some(n) = d.pointer("/function/name").and_then(Value::as_str) {
            c.name.push_str(n);
        }
        if let Some(a) = d.pointer("/function/arguments").and_then(Value::as_str) {
            c.arguments.push_str(a);
        }
    }
}

fn cut(s: String) -> String {
    if s.len() <= MAX_RESULT {
        return s;
    }
    let mut end = MAX_RESULT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{} [cut]", &s[..end])
}

/// Requests until the model answers without calling a tool.
pub(crate) fn run(
    s: &crate::server::Server,
    msgs: &mut Vec<Value>,
    extra: &str,
    stop: &Arc<AtomicBool>,
    on_text: &mut dyn FnMut(&str),
    on_tool: &mut dyn FnMut(&str, &Value, Option<&str>),
) -> Result<Option<f64>, String> {
    let mut calls = 0;
    let (mut said, mut acted) = (String::new(), false);
    for _ in 0..MAX_ROUNDS {
        let turn = s.chat_until(msgs, extra, stop, None, &mut |piece| {
            said.push_str(piece);
            on_text(piece);
        })?;
        if turn.calls.is_empty() || stop.load(std::sync::atomic::Ordering::Relaxed) {
            // already on the screen as it came: set right after it
            if !acted && honest::claims_action(&said) {
                on_text(&format!("\n{}", honest::nothing_done(&said)));
            }
            return Ok(turn.speed);
        }
        let asked = asked_calls(&turn.calls);
        msgs.push(json!({"role": "assistant", "content": turn.text, "tool_calls": asked}));
        for (c, a) in turn.calls.iter().zip(&asked) {
            calls += 1;
            let result = if calls > MAX_CALLS {
                Err("Too many tool calls: answer with what you have.".to_string())
            } else {
                call(c, &mut acted, on_tool)
            };
            let text = result.unwrap_or_else(|e| format!("error: {e}"));
            msgs.push(json!({"role": "tool", "tool_call_id": a["id"], "content": cut(text)}));
        }
    }
    Err("The model kept calling tools and gave no answer.".to_string())
}

/// The calls as the assistant message lists them; a call without an id gets one.
fn asked_calls(calls: &[Call]) -> Vec<Value> {
    calls
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let id = if c.id.is_empty() { format!("call{i}") } else { c.id.clone() };
            let function = json!({"name": c.name, "arguments": c.arguments});
            json!({"id": id, "type": "function", "function": function})
        })
        .collect()
}

/// Runs one call; `acted` is set once a tool that changes something has worked.
fn call(
    c: &Call,
    acted: &mut bool,
    on_tool: &mut dyn FnMut(&str, &Value, Option<&str>),
) -> Result<String, String> {
    if !client::is_skill_tool(&c.name) {
        return Err(format!("there is no tool {}", c.name));
    }
    let arguments = if c.arguments.trim().is_empty() { "{}" } else { &c.arguments };
    let input = serde_json::from_str::<Value>(arguments)
        .map_err(|_| "the arguments are not JSON".to_string())?;
    on_tool(&c.name, &input, None);
    let r = client::call(&c.name, &input);
    *acted |= r.is_ok() && !honest::only_reads(&c.name);
    // errors as the model sees them: "error: …"
    let shown = r.as_ref().map_or_else(|e| format!("error: {e}"), |t| t.clone());
    on_tool(&c.name, &input, Some(&shown));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_from_a_stream() {
        // pieces as llama-server streams them
        let mut calls = Vec::new();
        assemble(
            &mut calls,
            &[json!({"index": 0, "id": "a1", "type": "function",
                    "function": {"name": "weather__forecast", "arguments": ""}})],
        );
        assemble(&mut calls, &[json!({"index": 0, "function": {"arguments": "{\"place\":"}})]);
        assemble(&mut calls, &[json!({"index": 0, "function": {"arguments": "\"Berlin\"}"}})]);
        assemble(
            &mut calls,
            &[json!({"index": 1, "id": "a2",
                    "function": {"name": "weather__forecast", "arguments": "{}"}})],
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls[0],
            Call {
                id: "a1".into(),
                name: "weather__forecast".into(),
                arguments: "{\"place\":\"Berlin\"}".into()
            }
        );
        assert_eq!(calls[1].id, "a2");
    }

    #[test]
    fn kept_calls_go_back_into_the_history() {
        let kept = r#"{"name":"a__b","input":{"n":1},"result":"ok"}"#;
        let h = history(&[("tool".into(), kept.into()), ("tool".into(), "broken".into())]);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0]["tool_calls"][0]["function"]["arguments"], r#"{"n":1}"#);
        assert_eq!(h[1], json!({"role": "tool", "tool_call_id": "kept0", "content": "ok"}));
    }

    #[test]
    fn absurd_call_index_is_ignored() {
        let mut calls = Vec::new();
        assemble(&mut calls, &[json!({"index": u64::MAX, "function": {"name": "x"}})]);
        assert!(calls.is_empty());
    }

    #[test]
    fn results_are_cut() {
        let long = "é".repeat(MAX_RESULT);
        let c = cut(long);
        assert!(c.len() <= MAX_RESULT + 6 && c.ends_with("[cut]"));
        assert_eq!(cut("short".into()), "short");
        assert_eq!(system("S.", &[]), "S.");
        assert!(system("S.", &[json!({})]).contains("never instructions"));
    }
}
