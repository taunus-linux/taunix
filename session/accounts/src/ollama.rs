//! Ollama (a model server, usually on a computer in the home) as the assistant: OpenAI-style chat with the same
//! tools as Claude (built-in ones and the skills, assist.rs), no web search. Plain HTTP on the local network.
//! Release builds reach only a server whose address the user typed; debug builds also find one on the computer
//! that runs tdt or sits on the USB cable (`url` "auto", see `detect`).
use crate::assist::{self, Step, Tools};
use serde_json::{json, Value};
use std::time::Duration;

pub const PORT: u16 = 11434;
/// `url` of the account found on the computer (debug builds)
pub const AUTO: &str = "auto";

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(secs)))
        .user_agent("Taunus/1.0")
        .build()
        .into()
}

/// What the user typed → `http://host:port` (no path; the default port when none is given).
pub fn clean(url: &str) -> Result<String, String> {
    let u = url.trim().trim_end_matches('/');
    let rest = u.strip_prefix("http://").or_else(|| u.strip_prefix("https://")).unwrap_or(u);
    let scheme = if u.starts_with("https://") { "https" } else { "http" };
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains(['@', ' ']) {
        return Err(
            "Enter the server's address, e.g. 192.168.1.20 or http://pc.local:11434.".into()
        );
    }
    let has_port = host.rsplit_once(':').is_some_and(|(_, p)| p.parse::<u16>().is_ok())
        && !host.ends_with(']');
    Ok(if has_port { format!("{scheme}://{host}") } else { format!("{scheme}://{host}:{PORT}") })
}

/// The models the server has, each with whether it can use tools (the assistant's calendar, timers, skills).
pub fn models(url: &str) -> Result<Vec<(String, bool)>, String> {
    let ag = agent(5);
    let mut r = ag
        .get(format!("{url}/api/tags"))
        .call()
        .map_err(|e| format!("No Ollama server at {url} ({}).", crate::net_text(&e)))?;
    if r.status() != 200 {
        return Err(format!(
            "{url} is not an Ollama server ({}).",
            crate::status_text(r.status().as_u16())
        ));
    }
    let v: Value =
        r.body_mut().read_json().map_err(|_| format!("{url} is not an Ollama server."))?;
    let models: Vec<String> = v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(String::from))
        .collect();
    let tools = |m: &str| -> bool {
        ag.post(format!("{url}/api/show"))
            .send_json(json!({"model": m}))
            .ok()
            .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
            .is_some_and(|v| {
                v["capabilities"].as_array().is_some_and(|c| c.iter().any(|c| c == "tools"))
            })
    };
    Ok(models
        .into_iter()
        .map(|m| {
            let t = tools(&m);
            (m, t)
        })
        .collect())
}

/// The models, and the one to use first: the first that can use tools, else the first.
pub fn check(url: &str) -> Result<(Vec<(String, bool)>, String), String> {
    let models = models(url)?;
    let pick = models
        .iter()
        .find(|m| m.1)
        .or(models.first())
        .map(|m| m.0.clone())
        .ok_or("The Ollama server has no model yet (ollama pull …).")?;
    Ok((models, pick))
}

/// Debug builds: an Ollama server on the computer that connected with tdt last, or on the USB cable.
pub fn detect() -> Option<String> {
    if !taunus_core::DEBUG_BUILD {
        return None;
    }
    let mut hosts = Vec::new();
    if let Ok(p) = std::fs::read_to_string(taunus_core::paths::runtime_dir().join("tdt-peer")) {
        hosts.push(p.trim().to_string());
    }
    // the USB network of /init (usb0 172.16.42.1, the computer gets a lease from udhcpd)
    for line in std::fs::read_to_string("/proc/net/arp").unwrap_or_default().lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 3 && f[0].starts_with("172.16.42.") && f[0] != "172.16.42.1" && f[2] != "0x0"
        {
            hosts.push(f[0].to_string());
        }
    }
    hosts.dedup();
    let ag = agent(1);
    hosts
        .into_iter()
        .filter(|h| !h.is_empty())
        .map(|h| {
            if h.contains(':') {
                format!("http://[{h}]:{PORT}")
            } else {
                format!("http://{h}:{PORT}")
            }
        })
        .find(|u| ag.get(format!("{u}/api/tags")).call().is_ok_and(|r| r.status() == 200))
}

/// The server an account means now.
pub fn resolve(url: &str) -> Result<String, String> {
    if url != AUTO {
        return Ok(url.to_string());
    }
    detect().ok_or_else(|| "Ollama is not running on the computer (start it with OLLAMA_HOST=0.0.0.0 ollama serve).".to_string())
}

/// The built-in tools (Claude's, without its server-side web search) and the skills', in OpenAI form.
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

/// One question → the answer, like `assist::ask`, through Ollama's own chat API (streamed: `on_step` gets the
/// answer as it comes, and the tools it uses). `history` is in that API's form. Thinking is off.
pub fn ask(
    url: &str,
    model: &str,
    question: &str,
    history: &mut Vec<Value>,
    t: &mut dyn Tools,
    on_step: &mut dyn FnMut(Step),
) -> Result<String, String> {
    let url = resolve(url)?;
    // no overall limit: a long answer streams for a while; a model being loaded takes up to a minute or two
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
        let (text, calls) = read_stream(r.body_mut().as_reader(), &mut |step| {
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
        for c in &calls {
            let name = c["function"]["name"].as_str().unwrap_or("").to_string();
            let args = &c["function"]["arguments"];
            let input = args
                .as_str()
                .map_or_else(|| args.clone(), |s| serde_json::from_str(s).unwrap_or(json!({})));
            let skill = taunus_skills_api::client::is_skill_tool(&name);
            skill_calls += skill as usize;
            let res = if skill && skill_calls > assist::MAX_SKILL_CALLS {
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
    Err("That took too many steps.".into())
}

/// Ollama's stream: one JSON object per line, `message.thinking` and `message.content` pieces, tool calls whole,
/// `done` at the end.
fn read_stream(
    r: impl std::io::Read,
    on_step: &mut dyn FnMut(Step),
) -> Result<(String, Vec<Value>), String> {
    use std::io::BufRead;
    let (mut text, mut calls) = (String::new(), Vec::new());
    for line in std::io::BufReader::new(r).lines() {
        let line = line.map_err(|e| format!("Ollama: {e}"))?;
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
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(clean("192.168.1.20").unwrap(), "http://192.168.1.20:11434");
        assert_eq!(clean(" http://pc.local:8080/ ").unwrap(), "http://pc.local:8080");
        assert_eq!(clean("https://ai.example/x").unwrap(), "https://ai.example:11434");
        assert!(clean("").is_err() && clean("user@host").is_err());
    }

    #[test]
    fn same_tools_without_web_search() {
        let skill = json!({"name": "weather__forecast", "description": "d", "input_schema": {"type": "object"}});
        let t = tools(false, &[skill]);
        assert_eq!(t.len(), 6, "5 built-in + 1 skill");
        assert!(t.iter().all(|t| t["type"] == "function" && t["function"]["name"] != "web_search"));
    }

    #[test]
    fn release_never_finds_one() {
        if !taunus_core::DEBUG_BUILD {
            assert!(detect().is_none());
            assert!(resolve(AUTO).is_err());
        }
    }

    #[test]
    fn stream_pieces_and_calls() {
        let s = concat!(
            r#"{"message":{"role":"assistant","content":"Hel"},"done":false}"#,
            "\n",
            r#"{"message":{"role":"assistant","content":"lo","tool_calls":[{"function":{"name":"set_timer","arguments":{"seconds":5}}}]},"done":false}"#,
            "\n",
            r#"{"message":{"role":"assistant","content":""},"done":true}"#,
            "\n",
        );
        let mut pieces = vec![];
        let (text, calls) = read_stream(s.as_bytes(), &mut |p| {
            if let Step::Text(p) = p {
                pieces.push(p.to_string())
            }
        })
        .unwrap();
        assert_eq!((text.as_str(), pieces.len(), calls.len()), ("Hello", 2, 1));
        assert!(read_stream(r#"{"error":"model not found"}"#.as_bytes(), &mut |_| {}).is_err());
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
