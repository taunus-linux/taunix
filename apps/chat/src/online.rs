//! Chat with Claude or Ollama: when taunus-accountsd's assistant is one of them (an account, and Settings ›
//! Accounts allows it), questions go there (`{"ask"}` with this chat's own conversation), with the tools and the
//! skills. Ollama's answers come piece by piece, Claude's in one; both report their reasoning and tool calls.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

fn request(req: Value, wait: Duration) -> Result<Value, String> {
    request_streamed(req, wait, &mut |_| {})
}

/// The final reply to `req`; the progress replies before it (`delta`, `thinking`, `tool`) go to `on_progress`.
fn request_streamed(
    req: Value,
    wait: Duration,
    on_progress: &mut dyn FnMut(&Value),
) -> Result<Value, String> {
    let path = taunus_core::paths::runtime_dir().join("taunus-accountsd.sock");
    let mut s =
        UnixStream::connect(path).map_err(|_| "the accounts service is not running".to_string())?;
    s.set_read_timeout(Some(wait)).ok();
    let mut req = req;
    req["rid"] = json!(3);
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    for line in BufReader::new(s).lines() {
        let line = line.map_err(|_| "no answer in time".to_string())?;
        match serde_json::from_str::<Value>(&line) {
            Ok(v) if v["reply"] == 3 => {
                if v.get("answer").is_some()
                    || v.get("error").is_some()
                    || v.get("accounts").is_some()
                {
                    return Ok(v);
                }
                on_progress(&v);
            }
            _ => {}
        }
    }
    Err("the accounts service closed the connection".into())
}

/// The name of the assistant questions go to ("Claude", "Ollama"); None: the model on the device.
pub fn assistant() -> Option<&'static str> {
    let v = request(json!({"state": true}), Duration::from_secs(3)).ok()?;
    match v["assistant"].as_str()? {
        "claude" => Some("Claude"),
        "ollama" => Some("Ollama"),
        _ => None,
    }
}

/// `convo`: the conversation, ending with the question (user/assistant turns; no system prompt).
/// What comes before the answer is complete.
pub enum Event<'a> {
    Text(&'a str),
    Thinking(&'a str),
    Tool(&'a str, &'a Value),
    /// the tool's result, and whether it failed
    ToolDone(&'a str, bool),
}

/// `on_event` gets the answer as it comes (when the assistant streams), its reasoning and its tool calls.
pub fn ask(convo: &[(String, String)], on_event: &mut dyn FnMut(Event)) -> Result<String, String> {
    let (q, earlier) = convo.split_last().ok_or("nothing to ask")?;
    let earlier: Vec<Value> = earlier
        .iter()
        .filter(|(r, _)| r != "system")
        .map(|(r, c)| json!({"role": r, "content": c}))
        .collect();
    // the wait is between pieces
    let v = request_streamed(
        json!({"ask": q.1, "conversation": earlier, "stream": true}),
        Duration::from_secs(180),
        &mut |v| {
            if let Some(d) = v["delta"].as_str() {
                on_event(Event::Text(d));
            } else if let Some(t) = v["thinking"].as_str() {
                on_event(Event::Thinking(t));
            } else if v["tool"].is_object() {
                on_event(Event::Tool(
                    v["tool"]["name"].as_str().unwrap_or(""),
                    &v["tool"]["input"],
                ));
            } else if v["tool_result"].is_object() {
                on_event(Event::ToolDone(
                    v["tool_result"]["text"].as_str().unwrap_or(""),
                    v["tool_result"]["error"] == true,
                ));
            }
        },
    )?;
    match v["answer"].as_str() {
        Some(a) => Ok(a.to_string()),
        None => Err(v["error"].as_str().unwrap_or("Claude did not answer").to_string()),
    }
}
