//! Chat's own conversation in the form each assistant wants. It keeps the tool calls of earlier
//! turns: a model that only sees "I have set the timer" learns that saying so is enough.
use serde_json::{json, Value};

/// `messages`: `{"role": "user"|"assistant", "content": text}` and `{"role": "tool", "content":
/// record}`, a record being the JSON text `{"name", "input", "result", "failed"}`. Claude's form if
/// `claude`, else Ollama's.
pub fn conversation(messages: &[Value], claude: bool) -> Vec<Value> {
    let mut out = Vec::new();
    let mut calls: Vec<Value> = Vec::new();
    for m in messages {
        let Some(text) = m["content"].as_str() else { continue };
        match m["role"].as_str() {
            Some("tool") => calls
                .extend(serde_json::from_str::<Value>(text).ok().filter(|r| r["name"].is_string())),
            Some(role @ ("user" | "assistant")) => {
                flush(&mut out, &mut calls, claude);
                out.push(json!({"role": role, "content": text}));
            }
            _ => {}
        }
    }
    flush(&mut out, &mut calls, claude);
    out
}

/// The calls made since the last message, and their results.
fn flush(out: &mut Vec<Value>, calls: &mut Vec<Value>, claude: bool) {
    if calls.is_empty() {
        return;
    }
    let id = |i: usize| format!("toolu_kept_{}_{i}", out.len());
    let input = |r: &Value| if r["input"].is_object() { r["input"].clone() } else { json!({}) };
    let result = |r: &Value| r["result"].as_str().unwrap_or("").to_string();
    let (asked, results): (Value, Vec<Value>) = if claude {
        let uses: Vec<Value> = calls
            .iter()
            .enumerate()
            .map(|(i, r)| {
                json!({"type": "tool_use", "id": id(i), "name": r["name"], "input": input(r)})
            })
            .collect();
        let done: Vec<Value> = calls
            .iter()
            .enumerate()
            .map(|(i, r)| {
                json!({"type": "tool_result", "tool_use_id": id(i), "content": result(r),
                    "is_error": r["failed"] == true})
            })
            .collect();
        (
            json!({"role": "assistant", "content": uses}),
            vec![json!({"role": "user", "content": done})],
        )
    } else {
        let uses: Vec<Value> = calls
            .iter()
            .map(|r| json!({"function": {"name": r["name"], "arguments": input(r)}}))
            .collect();
        let done = calls
            .iter()
            .map(|r| json!({"role": "tool", "tool_name": r["name"], "content": result(r)}))
            .collect();
        (json!({"role": "assistant", "content": "", "tool_calls": uses}), done)
    };
    out.push(asked);
    out.extend(results);
    calls.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_stay_between_question_and_answer() {
        let record = r#"{"name":"set_timer","input":{"seconds":60},"result":"ok","failed":false}"#;
        let m = [
            json!({"role":"user","content":"timer"}),
            json!({"role":"tool","content":record}),
            json!({"role":"assistant","content":"Done."}),
        ];
        let ollama = conversation(&m, false);
        assert_eq!(
            ollama.iter().map(|m| m["role"].as_str().unwrap()).collect::<Vec<_>>(),
            ["user", "assistant", "tool", "assistant"]
        );
        assert_eq!(ollama[1]["tool_calls"][0]["function"]["name"], "set_timer");
        let claude = conversation(&m, true);
        assert_eq!(claude[1]["content"][0]["id"], claude[2]["content"][0]["tool_use_id"]);
        assert_eq!(claude.len(), 4);
    }
}
