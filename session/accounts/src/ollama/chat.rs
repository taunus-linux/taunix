//! One question to Ollama's chat API: the tools in its form, the rounds, the stream.
use super::resolve;
use crate::assist::{self, Step, Tools};
use serde_json::{json, Value};
use std::time::Duration;

/// The built-in tools (Claude's, without its server-side web search) and the skills', in OpenAI
/// form.
fn tools(home: bool, skills: &[Value]) -> Vec<Value> {
    let builtin = assist::tools(home);
    builtin
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t.get("input_schema").is_some())
        .chain(skills)
        .map(taunus_skills_api::client::openai)
        .collect()
}

/// One question → the answer, like `assist::ask`, through Ollama's own chat API (streamed:
/// `on_step` gets the answer as it comes, and the tools it uses). `history` is in that API's form.
/// Thinking is off.
pub fn ask(
    url: &str,
    model: &str,
    question: &str,
    history: &mut Vec<Value>,
    t: &mut dyn Tools,
    on_step: &mut dyn FnMut(Step),
) -> Result<String, String> {
    let url = resolve(url)?;
    // no overall limit: a long answer streams for a while; a model being loaded takes up to a
    // minute or two
    let ag: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_recv_response(Some(Duration::from_secs(180)))
        .user_agent("Taunus/1.0")
        .build()
        .into();
    let home = t.home().is_some();
    let now = chrono::Local::now().format("%A, %Y-%m-%d %H:%M %Z");
    history.push(json!({"role": "user", "content": format!("[{now}] {question}")}));
    let tools = tools(home, &taunus_skills_api::client::tools());
    let mut skill_calls = 0;
    let mut with_tools = true;
    let mut said = String::new();
    for _ in 0..8 {
        if t.cancelled() {
            history.pop();
            return Err(assist::CANCELLED.into());
        }
        let mut msgs = vec![json!({"role": "system", "content": assist::system_prompt(home)})];
        msgs.extend(history.iter().cloned());
        // models that can reason do so unless told not to
        let mut body = json!({"model": model, "messages": msgs, "stream": true, "think": false});
        if with_tools {
            body["tools"] = json!(tools);
        }
        let mut r = ag.post(format!("{url}/api/chat")).send_json(&body).map_err(|e| {
            history.pop();
            format!("Ollama: {}", crate::net_text(&e))
        })?;
        let code = r.status().as_u16();
        if code != 200 {
            let v: Value = r.body_mut().read_json().unwrap_or_default();
            let msg = v["error"].as_str().unwrap_or("");
            // a model that cannot use tools still answers
            if code == 400 && with_tools && msg.contains("does not support tools") {
                with_tools = false;
                continue;
            }
            history.pop();
            eprintln!("taunus-accountsd: ollama {code}: {msg}");
            return Err(if msg.is_empty() {
                crate::status_text(code)
            } else {
                format!("Ollama: {msg}")
            });
        }
        let cancelled = || t.cancelled();
        let (text, calls) = read_stream(r.body_mut().as_reader(), &cancelled, &mut |step| {
            if let Step::Text(piece) = step {
                said.push_str(piece);
            }
            on_step(step);
        })
        .inspect_err(|_| {
            history.pop();
        })?;
        history.push(json!({"role": "assistant", "content": text, "tool_calls": calls}));
        if calls.is_empty() {
            // all of it, as streamed (text before a tool call too)
            let all = said.trim().to_string();
            return Ok(if all.is_empty() { "Done.".into() } else { all });
        }
        // text before a tool call goes on in the same answer
        if !said.is_empty() && !said.ends_with(char::is_whitespace) {
            said.push('\n');
            on_step(Step::Text("\n"));
        }
        run_calls(t, &calls, history, &mut skill_calls, on_step);
    }
    Err("That took too many steps.".into())
}

/// Runs the tool calls of an answer and puts their results in `history`.
fn run_calls(
    t: &mut dyn Tools,
    calls: &[Value],
    history: &mut Vec<Value>,
    skill_calls: &mut usize,
    on_step: &mut dyn FnMut(Step),
) {
    for c in calls {
        let name = c["function"]["name"].as_str().unwrap_or("").to_string();
        let args = &c["function"]["arguments"];
        let input = args
            .as_str()
            .map_or_else(|| args.clone(), |s| serde_json::from_str(s).unwrap_or(json!({})));
        let skill = taunus_skills_api::client::is_skill_tool(&name);
        *skill_calls += skill as usize;
        let res = if t.cancelled() {
            Err(assist::CANCELLED.into())
        } else if skill && *skill_calls > assist::MAX_SKILL_CALLS {
            Err("Too many skill calls for one question: answer with what you have.".into())
        } else {
            on_step(Step::Tool(&name, &input));
            assist::run_tool(&crate::agent(), t, &name, &input)
        };
        let (text, err) = match res {
            Ok(s) => (s, false),
            Err(e) => (format!("error: {e}"), true),
        };
        on_step(Step::ToolDone(&text, err));
        history.push(json!({"role": "tool", "tool_name": name, "content": text}));
    }
}

/// Ollama's stream: one JSON object per line, `message.thinking` and `message.content` pieces, tool
/// calls whole, `done` at the end. `cancelled` gives up between pieces (which stops the model).
fn read_stream(
    r: impl std::io::Read,
    cancelled: &dyn Fn() -> bool,
    on_step: &mut dyn FnMut(Step),
) -> Result<(String, Vec<Value>), String> {
    use std::io::BufRead;
    let (mut text, mut calls) = (String::new(), Vec::new());
    for line in std::io::BufReader::new(r).lines() {
        let line = line.map_err(|e| format!("Ollama: {e}"))?;
        if cancelled() {
            return Err(assist::CANCELLED.into());
        }
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if let Some(e) = v["error"].as_str() {
            return Err(format!("Ollama: {e}"));
        }
        if let Some(piece) = v["message"]["thinking"].as_str().filter(|p| !p.is_empty()) {
            on_step(Step::Thinking(piece));
        }
        if let Some(piece) = v["message"]["content"].as_str().filter(|p| !p.is_empty()) {
            text.push_str(piece);
            on_step(Step::Text(piece));
        }
        calls.extend(v["message"]["tool_calls"].as_array().into_iter().flatten().cloned());
        if v["done"] == true {
            break;
        }
    }
    Ok((text, calls))
}

#[cfg(test)]
mod tests {
    use super::super::{check, clean};
    use super::*;

    #[test]
    fn same_tools_without_web_search() {
        let skill = json!({"name": "weather__forecast", "description": "d",
            "input_schema": {"type": "object"}});
        let t = tools(false, &[skill]);
        assert_eq!(t.len(), 6, "5 built-in + 1 skill");
        assert!(t.iter().all(|t| t["type"] == "function" && t["function"]["name"] != "web_search"));
    }

    #[test]
    fn stream_pieces_and_calls() {
        let s = concat!(
            r#"{"message":{"role":"assistant","content":"Hel"},"done":false}"#,
            "\n",
            r#"{"message":{"role":"assistant","content":"lo","tool_calls":"#,
            r#"[{"function":{"name":"set_timer","arguments":{"seconds":5}}}]},"done":false}"#,
            "\n",
            r#"{"message":{"role":"assistant","content":""},"done":true}"#,
            "\n",
        );
        let mut pieces = vec![];
        let (text, calls) = read_stream(s.as_bytes(), &|| false, &mut |p| {
            if let Step::Text(p) = p {
                pieces.push(p.to_string())
            }
        })
        .unwrap();
        assert_eq!((text.as_str(), pieces.len(), calls.len()), ("Hello", 2, 1));
        let error = r#"{"error":"model not found"}"#.as_bytes();
        assert!(read_stream(error, &|| false, &mut |_| {}).is_err());
        let gone = read_stream(s.as_bytes(), &|| true, &mut |_| panic!("read on"));
        assert_eq!(gone, Err(assist::CANCELLED.to_string()));
    }

    struct NoTools;
    impl Tools for NoTools {
        fn events(&mut self, _: i64, _: i64) -> Vec<crate::Event> {
            vec![]
        }
        fn clock(&mut self, req: Value) -> Result<(), String> {
            eprintln!("clock {req}");
            Ok(())
        }
        fn home(&self) -> Option<(String, String)> {
            None
        }
    }

    /// TAUNUS_OLLAMA_TEST=http://localhost:11434: a real question with a tool call.
    #[test]
    fn live() {
        let Ok(url) = std::env::var("TAUNUS_OLLAMA_TEST") else { return };
        let url = clean(&url).unwrap();
        let (models, pick) = check(&url).unwrap();
        eprintln!("models {models:?}, using {pick}");
        let mut h = vec![];
        let mut streamed = String::new();
        let a = ask(
            &url,
            &pick,
            "Set a timer for 3 minutes, then tell me in one short sentence.",
            &mut h,
            &mut NoTools,
            &mut |p| {
                if let Step::Text(p) = p {
                    streamed.push_str(p)
                }
            },
        )
        .unwrap();
        assert!(streamed.contains(a.trim()), "streamed {streamed:?}");
        eprintln!("answer: {a}\n{h:#?}");
        assert!(h.iter().any(|m| m["role"] == "tool"), "no tool call");
    }
}
