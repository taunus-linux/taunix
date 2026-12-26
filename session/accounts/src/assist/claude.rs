//! Claude (Messages API, raw HTTP: there is no official Rust SDK).
use super::toolbox::{all_tools, run_tool};
use super::{system_prompt, Step, Tools, CANCELLED, DEFAULT_MODEL, MAX_SKILL_CALLS};
use serde_json::{json, Value};

const API: &str = "https://api.anthropic.com/v1/messages";

/// One question → the answer text. `history` holds earlier turns of this conversation (kept by
/// the caller for follow-ups) and gets this turn appended.
pub fn ask(
    key: &str,
    model: &str,
    question: &str,
    history: &mut Vec<Value>,
    t: &mut dyn Tools,
    on_step: &mut dyn FnMut(Step),
) -> Result<String, String> {
    let ag = crate::agent();
    let home = t.home().is_some();
    let now = chrono::Local::now().format("%A, %Y-%m-%d %H:%M %Z");
    history.push(json!({"role":"user","content":format!("[{now}] {question}")}));
    let model = if model.is_empty() { DEFAULT_MODEL } else { model };
    let skills = taunus_skills_api::client::tools();
    let mut skill_calls = 0;
    for _ in 0..8 {
        if t.cancelled() {
            return Err(CANCELLED.into());
        }
        let body = json!({
            "model": model,
            "max_tokens": 16000,
            "system": system_prompt(home),
            "tools": all_tools(home, &skills),
            "messages": history,
            // a spoken answer must come fast; the tools do the heavy lifting
            "thinking": {"type": "disabled"},
            "output_config": {"effort": "low"},
            "cache_control": {"type": "ephemeral"},
        });
        let (code, v) = post(&ag, key, &body)?;
        if code != 200 {
            history.pop();
            return Err(api_error(code, &v));
        }
        let content = v["content"].clone();
        history.push(json!({"role":"assistant","content":content}));
        show_server_side(&content, on_step);
        match v["stop_reason"].as_str().unwrap_or("") {
            "tool_use" => {
                let results = run_calls(&ag, t, &content, &mut skill_calls, on_step);
                history.push(json!({"role":"user","content":results}));
            }
            // server tool (web search) needs another round
            "pause_turn" => {}
            "refusal" => return Ok("Sorry, I can't help with that.".into()),
            _ => return Ok(answer_text(&content)),
        }
    }
    Err("That took too many steps.".into())
}

/// One Messages API request: the status and the answer.
fn post(ag: &ureq::Agent, key: &str, body: &Value) -> Result<(u16, Value), String> {
    let mut r = ag
        .post(API)
        .header("x-api-key", key)
        .header("anthropic-version", "2026-10-21")
        .config()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build()
        .send_json(body)
        .map_err(|e| crate::net_text(&e))?;
    let code = r.status().as_u16();
    let v: Value =
        r.body_mut().with_config().limit(16 << 20).read_json().map_err(|e| crate::net_text(&e))?;
    Ok((code, v))
}

/// A refused request in words a person can act on.
fn api_error(code: u16, v: &Value) -> String {
    let msg = v["error"]["message"].as_str().unwrap_or("");
    eprintln!("taunus-accountsd: claude {code}: {msg}");
    match code {
        401 => "The Claude API key was refused.".into(),
        429 | 529 => "Claude is busy right now. Try again in a moment.".into(),
        400 if msg.contains("credit") => "The Claude account is out of credit.".into(),
        _ => crate::status_text(code),
    }
}

/// What happened on Anthropic's side: reasoning, web searches.
fn show_server_side(content: &Value, on_step: &mut dyn FnMut(Step)) {
    for b in content.as_array().into_iter().flatten() {
        match b["type"].as_str() {
            Some("thinking") => on_step(Step::Thinking(b["thinking"].as_str().unwrap_or(""))),
            Some("server_tool_use") => {
                on_step(Step::Tool(b["name"].as_str().unwrap_or(""), &b["input"]))
            }
            _ => {}
        }
    }
}

/// Runs the tool calls of an answer; returns the `tool_result` blocks.
fn run_calls(
    ag: &ureq::Agent,
    t: &mut dyn Tools,
    content: &Value,
    skill_calls: &mut usize,
    on_step: &mut dyn FnMut(Step),
) -> Vec<Value> {
    let mut results = vec![];
    for b in content.as_array().into_iter().flatten().filter(|b| b["type"] == "tool_use") {
        let name = b["name"].as_str().unwrap_or("");
        let skill = taunus_skills_api::client::is_skill_tool(name);
        *skill_calls += skill as usize;
        let res = if t.cancelled() {
            Err(CANCELLED.into())
        } else if skill && *skill_calls > MAX_SKILL_CALLS {
            Err("Too many skill calls for one question: answer with what you have.".into())
        } else {
            on_step(Step::Tool(name, &b["input"]));
            run_tool(ag, t, name, &b["input"])
        };
        let (text, err) = match res {
            Ok(s) => (s, false),
            Err(e) => (e, true),
        };
        on_step(Step::ToolDone(&text, err));
        results.push(
            json!({"type":"tool_result","tool_use_id":b["id"],"content":text,"is_error":err}),
        );
    }
    results
}

fn answer_text(content: &Value) -> String {
    let text: Vec<&str> = content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    let text = text.join(" ").trim().to_string();
    if text.is_empty() {
        "Done.".into()
    } else {
        text
    }
}

/// Checks a Claude API key with the free models endpoint.
pub fn claude_check(key: &str) -> Result<(), String> {
    let ag = crate::agent();
    let r = ag
        .get("https://api.anthropic.com/v1/models?limit=1")
        .header("x-api-key", key)
        .header("anthropic-version", "2026-10-21")
        .call()
        .map_err(|e| crate::net_text(&e))?;
    match r.status().as_u16() {
        200 => Ok(()),
        401 | 403 => Err("The API key was refused.".into()),
        c => Err(crate::status_text(c)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Gone;
    impl Tools for Gone {
        fn cancelled(&self) -> bool {
            true
        }
        fn events(&mut self, _: i64, _: i64) -> Vec<crate::Event> {
            vec![]
        }
        fn clock(&mut self, _: Value) -> Result<(), String> {
            panic!("a tool ran")
        }
        fn home(&self) -> Option<(String, String)> {
            None
        }
    }

    #[test]
    fn a_cancelled_question_asks_nothing_and_runs_no_tool() {
        let r = ask("no key", "", "hi", &mut vec![], &mut Gone, &mut |_| {});
        assert_eq!(r, Err(CANCELLED.to_string()));
        let call = json!([{"type": "tool_use", "id": "1", "name": "set_timer", "input": {}}]);
        let results = run_calls(&crate::agent(), &mut Gone, &call, &mut 0, &mut |_| {});
        assert_eq!(results[0]["content"], CANCELLED);
    }
}
