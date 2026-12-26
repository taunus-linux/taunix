//! One conversation turn over the streaming chat endpoint.
use crate::http::{error_text, post_request, status_code, Dechunk, Interruptible};
use crate::server::Server;
use crate::tools;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Longest a warm-up may take (a full context read at ~4 tokens/s is about 9 minutes).
const WARM_MAX: Duration = Duration::from_secs(600);

/// What one request gave.
#[derive(Default)]
pub(crate) struct Turn {
    pub text: String,
    pub calls: Vec<tools::Call>,
    pub speed: Option<f64>,
}

impl Server {
    /// Process `system` once so it sits in the server's prompt cache: later requests that start
    /// with it only pay for their new tokens (reading is slow here, ~4 tokens/s for Qwen3 1.7B).
    pub fn warm(&self, system: &str, extra: &str) -> Result<(), String> {
        let msgs = [
            serde_json::json!({"role": "system", "content": tools::system(system, &self.tools)}),
            serde_json::json!({"role": "user", "content": "Hi"}),
        ];
        let extra = if extra.is_empty() {
            r#""max_tokens":1"#.to_string()
        } else {
            format!(r#"{extra},"max_tokens":1"#)
        };
        // a wedged server must not hold Chat's start forever (reading a long prompt takes
        // minutes here)
        let deadline = Instant::now() + WARM_MAX;
        self.chat_until(
            &msgs,
            &extra,
            &Arc::new(AtomicBool::new(false)),
            Some(deadline),
            &mut |_| {},
        )
        .map(|_| ())
    }

    /// Send the conversation; `on_text` gets the answer piece by piece. With skills, the model may
    /// call their tools first (tools.rs); `on_tool` hears of each call (name, input, None) and its
    /// result (…, Some(text), "error: …" when it failed). Returns the generation speed (tokens/s)
    /// when the server reported it. `stop` ends the answer early (it closes the connection, which
    /// makes the server stop generating).
    pub fn chat(
        &self,
        messages: &[(String, String)],
        extra: &str,
        stop: &Arc<AtomicBool>,
        mut on_text: impl FnMut(&str),
        mut on_tool: impl FnMut(&str, &serde_json::Value, Option<&str>),
    ) -> Result<Option<f64>, String> {
        let mut msgs = tools::history(messages);
        if let Some(m) = msgs.first_mut().filter(|m| m["role"] == "system") {
            m["content"] = tools::system(m["content"].as_str().unwrap_or(""), &self.tools).into();
        }
        tools::run(self, &mut msgs, extra, stop, &mut on_text, &mut on_tool)
    }

    /// One request: the text goes to `on_text`, the tool calls it asked for come back.
    pub(crate) fn chat_until(
        &self,
        msgs: &[Value],
        extra: &str,
        stop: &Arc<AtomicBool>,
        deadline: Option<Instant>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<Turn, String> {
        let body = request_body(msgs, &self.tools, extra);
        let mut s = self.connect().map_err(|e| format!("model server: {e}"))?;
        let req = post_request("/v1/chat/completions", &self.key, &body);
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        // checks `stop` between reads
        s.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
        let closer = s.try_clone().map_err(|e| e.to_string())?;
        let mut r = BufReader::new(Interruptible { s, stop: stop.clone(), deadline });

        let (code, chunked) = read_head(&mut r)?;
        let mut body: Box<dyn BufRead> =
            if chunked { Box::new(BufReader::new(Dechunk::new(r))) } else { Box::new(r) };
        if code != 200 {
            let mut text = String::new();
            // the status code is reported even when the error body cannot be read
            let _ = body.read_to_string(&mut text);
            return Err(error_text(code, &text));
        }
        let turn = read_stream(&mut body, stop, on_text)?;
        let _ = closer.shutdown(Shutdown::Both);
        Ok(turn)
    }
}

fn request_body(msgs: &[Value], tools: &[Value], extra: &str) -> String {
    let mut req = json!({
        "messages": msgs,
        "stream": true,
        "cache_prompt": true,
        "temperature": 0.7,
        "top_p": 0.8,
        "top_k": 20
    });
    if !tools.is_empty() {
        req["tools"] = tools.to_vec().into();
    }
    let mut body = req.to_string();
    if !extra.is_empty() {
        body.pop();
        body.push(',');
        body.push_str(extra);
        body.push('}');
    }
    body
}

/// Status line and headers: the status code, and whether the body is chunked.
fn read_head(r: &mut impl BufRead) -> Result<(u16, bool), String> {
    let mut status = String::new();
    r.read_line(&mut status).map_err(|e| e.to_string())?;
    let code = status_code(&status).unwrap_or(0);
    let mut chunked = false;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).map_err(|e| e.to_string())? == 0 || h == "\r\n" {
            return Ok((code, chunked));
        }
        let h = h.to_ascii_lowercase();
        if h.starts_with("transfer-encoding:") && h.contains("chunked") {
            chunked = true;
        }
    }
}

/// The server-sent events of the answer, until `[DONE]` or `stop`. A body that ends before the
/// answer was said to be finished is an error.
fn read_stream(
    body: &mut dyn BufRead,
    stop: &AtomicBool,
    on_text: &mut dyn FnMut(&str),
) -> Result<Turn, String> {
    let mut turn = Turn::default();
    let mut line = String::new();
    let mut finished = false;
    loop {
        line.clear();
        match body.read_line(&mut line) {
            Ok(0) if finished || stop.load(Ordering::Relaxed) => break,
            Ok(0) => return Err("model server: the answer was cut off".into()),
            Ok(_) => {}
            // stopped
            Err(e)
                if e.kind() == std::io::ErrorKind::ConnectionAborted
                    && stop.load(Ordering::Relaxed) =>
            {
                break
            }
            Err(e) => return Err(e.to_string()),
        }
        let Some(data) = line.trim_end().strip_prefix("data: ") else { continue };
        if data == "[DONE]" {
            break;
        }
        let v = match serde_json::from_str::<Value>(data) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("model server: unreadable stream event: {e}");
                continue;
            }
        };
        finished |= v.pointer("/choices/0/finish_reason").is_some_and(Value::is_string);
        take_event(&mut turn, &v, on_text)?;
    }
    Ok(turn)
}

fn take_event(turn: &mut Turn, v: &Value, on_text: &mut dyn FnMut(&str)) -> Result<(), String> {
    if let Some(t) = v.pointer("/choices/0/delta/content").and_then(Value::as_str) {
        on_text(t);
        turn.text.push_str(t);
    }
    if let Some(calls) = v.pointer("/choices/0/delta/tool_calls").and_then(Value::as_array) {
        tools::assemble(&mut turn.calls, calls);
    }
    if let Some(tps) = v.pointer("/timings/predicted_per_second").and_then(Value::as_f64) {
        turn.speed = Some(tps);
    }
    if let Some(e) = v.get("error") {
        return Err(e.get("message").and_then(Value::as_str).unwrap_or("error").to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_fields_join_the_body() {
        let body = request_body(&[], &[], r#""max_tokens":1"#);
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["max_tokens"], 1);
        assert_eq!(v["cache_prompt"], true);
        assert!(v.get("tools").is_none());
    }

    #[test]
    fn head_says_chunked() {
        let mut r = &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nrest"[..];
        assert_eq!(read_head(&mut r), Ok((200, true)));
        assert_eq!(r, b"rest");
    }

    #[test]
    fn stream_skips_unreadable_events() {
        let mut body = &b"data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\
            data: not json\n\
            data: {\"choices\":[{\"delta\":{\"content\":\"b\"}}]}\n\
            data: [DONE]\n"[..];
        let mut said = String::new();
        let stop = AtomicBool::new(false);
        let turn = read_stream(&mut body, &stop, &mut |t| said.push_str(t)).unwrap();
        assert_eq!((turn.text.as_str(), said.as_str()), ("ab", "ab"));
    }

    #[test]
    fn a_cut_stream_is_no_answer() {
        let part = "data: {\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n";
        let done = "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n";
        let stop = AtomicBool::new(false);
        let read = |s: &str| read_stream(&mut s.as_bytes(), &stop, &mut |_| {});
        assert!(read(part).is_err());
        assert_eq!(read(&format!("{part}{done}")).unwrap().text, "a");
    }

    #[test]
    fn stream_reports_server_errors() {
        let mut body = &b"data: {\"error\":{\"message\":\"context full\"}}\n"[..];
        let r = read_stream(&mut body, &AtomicBool::new(false), &mut |_| {});
        assert_eq!(r.err().as_deref(), Some("context full"));
    }
}
