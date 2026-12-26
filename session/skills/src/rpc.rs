//! A running skill and the conversation with it: MCP's JSON-RPC 2.0, one message per line on its
//! stdin/stdout. skillsd sends `initialize`, `tools/list` (must name exactly the manifest's tools)
//! and `tools/call`; while a call runs, the skill may ask skillsd `taunus/*` requests, which the
//! broker answers or refuses. Every wait has a deadline, and a line is at most 1 MB: a skill that
//! stalls or floods is ended.
use crate::manifest::Skill;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

const MAX_LINE: usize = 1 << 20;
/// What the model gets of one result.
pub const MAX_RESULT: usize = 16 << 10;
pub const CALL_TIME: Duration = Duration::from_secs(20);

pub struct Running {
    child: Child,
    stdin: ChildStdin,
    out: Lines,
    next: u64,
    pub used: Instant,
}

struct Lines {
    fd: ChildStdout,
    buf: Vec<u8>,
}

impl Lines {
    /// The next line, by `until`.
    fn next(&mut self, until: Instant) -> Result<String, String> {
        loop {
            if let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=i).collect();
                return Ok(String::from_utf8_lossy(&line).trim_end().to_string());
            }
            if self.buf.len() > MAX_LINE {
                return Err("the skill wrote a line longer than 1 MB".into());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the skill did not answer in time".into());
            }
            let mut p = libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if unsafe { libc::poll(&mut p, 1, left.as_millis().min(i32::MAX as u128) as i32) } <= 0
            {
                continue;
            }
            let mut chunk = [0u8; 16384];
            match self.fd.read(&mut chunk) {
                Ok(0) => return Err("the skill ended".into()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

/// How the sandbox is started (tests point it at the repo's SDK).
pub struct Launch {
    pub exe: std::path::PathBuf,
    pub sdk: std::path::PathBuf,
}

impl Running {
    pub fn start(skill: &Skill, launch: &Launch) -> Result<Running, String> {
        let data = if skill.perms.storage {
            let d = taunus_core::paths::data_dir().join("skill-data").join(&skill.id);
            std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
            d.to_string_lossy().into_owned()
        } else {
            "-".into()
        };
        let log = std::fs::File::create(format!("/tmp/taunus-skill-{}.log", skill.id))
            .map(Stdio::from)
            .unwrap_or(Stdio::null());
        let mut child = Command::new(&launch.exe)
            .arg("--sandbox")
            .arg(&skill.dir)
            .arg(&skill.entry)
            .arg(&launch.sdk)
            .arg(&data)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .spawn()
            .map_err(|e| format!("starting the sandbox: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let out = Lines { fd: child.stdout.take().ok_or("no stdout")?, buf: Vec::new() };
        let mut r = Running { child, stdin, out, next: 0, used: Instant::now() };
        r.handshake(skill)?;
        Ok(r)
    }

    /// `initialize`, then `tools/list`, which must name exactly the manifest's tools.
    fn handshake(&mut self, skill: &Skill) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(10);
        let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "taunus-skillsd", "version": "1"}});
        self.request("initialize", hello, until, &mut |_, _| Err("not now".into()))?;
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        let list =
            self.request("tools/list", json!({}), until, &mut |_, _| Err("not now".into()))?;
        let mut offered: Vec<&str> = list["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["name"].as_str())
            .collect();
        let mut declared: Vec<&str> = skill.tools.iter().map(|t| t.name.as_str()).collect();
        offered.sort();
        declared.sort();
        if offered != declared {
            return Err(format!("the skill offers {offered:?}, its manifest {declared:?}"));
        }
        Ok(())
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        self.stdin.write_all(format!("{v}\n").as_bytes()).map_err(|_| "the skill ended".to_string())
    }

    /// One request; the skill's own requests in between go to `host` (method, params → result or
    /// error text).
    fn request(
        &mut self,
        method: &str,
        params: Value,
        until: Instant,
        host: &mut dyn FnMut(&str, &Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let line = self.out.next(until)?;
            let Ok(m) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(method) = m["method"].as_str() {
                // a notification (no id) needs no answer
                if !m["id"].is_null() {
                    let reply = match host(method, &m["params"]) {
                        Ok(result) => json!({"jsonrpc": "2.0", "id": m["id"], "result": result}),
                        Err(e) => {
                            let error = json!({"code": -32000, "message": e});
                            json!({"jsonrpc": "2.0", "id": m["id"], "error": error})
                        }
                    };
                    self.send(&reply)?;
                }
                continue;
            }
            if m["id"] != id {
                continue;
            }
            if let Some(e) = m.get("error") {
                return Err(e["message"].as_str().unwrap_or("error").to_string());
            }
            return Ok(m["result"].clone());
        }
    }

    /// `tools/call`: the result as text for the model (cut at MAX_RESULT), or the tool's error
    /// (inner Err). The outer Err is the process failing (ended, late, garbled): it is not used
    /// again.
    pub fn call(
        &mut self,
        tool: &str,
        input: &Value,
        host: &mut dyn FnMut(&str, &Value) -> Result<Value, String>,
    ) -> Result<Result<String, String>, String> {
        self.used = Instant::now();
        let r = self.request(
            "tools/call",
            json!({"name": tool, "arguments": input}),
            Instant::now() + CALL_TIME,
            host,
        );
        self.used = Instant::now();
        let r = r?;
        let text = match r.get("structuredContent") {
            Some(v) if !v.is_null() => v.to_string(),
            _ => r["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        let text = cut(&text);
        Ok(if r["isError"] == true { Err(text) } else { Ok(text) })
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn cut(s: &str) -> String {
    if s.len() <= MAX_RESULT {
        return s.to_string();
    }
    let mut end = MAX_RESULT;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{} [cut]", &s[..end])
}
