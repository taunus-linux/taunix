//! Ollama (a model server, usually on a computer in the home) as the assistant: OpenAI-style chat
//! with the same tools as Claude (built-in ones and the skills, assist.rs), no web search. Plain
//! HTTP on the local network. Release builds reach only a server whose address the user typed;
//! debug builds also find one on the computer that runs tdt or sits on the USB cable (`url` "auto",
//! see `detect`).

mod chat;

pub use chat::ask;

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

/// The models the server has, each with whether it can use tools (the assistant's calendar, timers,
/// skills).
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

/// Debug builds: an Ollama server on the computer that connected with tdt last, or on the USB
/// cable.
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
    detect().ok_or_else(|| {
        "Ollama is not running on the computer (start it with \
    OLLAMA_HOST=0.0.0.0 ollama serve)."
            .to_string()
    })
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
    fn release_never_finds_one() {
        if !taunus_core::DEBUG_BUILD {
            assert!(detect().is_none());
            assert!(resolve(AUTO).is_err());
        }
    }
}
