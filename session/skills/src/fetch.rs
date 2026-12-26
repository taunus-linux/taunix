//! `taunus/fetch` for skills with the `net` permission: skillsd fetches, the skill never has a
//! network. HTTPS only, only the hosts in its manifest (exactly; no other port, no user info), no
//! redirects followed (the skill gets the 3xx and may ask again, checked again), no cookies or
//! device credentials, 10 s, 1 MB.
use serde_json::{json, Value};
use std::time::Duration;

const MAX_BODY: u64 = 1 << 20;
const MAX_SEND: usize = 64 << 10;

/// The host of an `https://` URL, if it is one we can check (lowercase, no port, no user info).
pub fn https_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains(['@', ':', '[', '%', '\\']) {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// Whether a skill allowed `allowed` may fetch `url`.
pub fn allowed(url: &str, hosts: &[String]) -> Result<(), String> {
    let host =
        https_host(url).ok_or_else(|| format!("only https:// URLs without a port: {url}"))?;
    if hosts.iter().any(|h| *h == host) {
        Ok(())
    } else {
        Err(format!("{host} is not one of the hosts this skill may reach"))
    }
}

/// The string at `key`, `default` when absent; anything else is refused.
fn text<'a>(params: &'a Value, key: &str, default: &'a str) -> Result<&'a str, String> {
    match &params[key] {
        Value::Null => Ok(default),
        v => v.as_str().ok_or_else(|| format!("\"{key}\" must be a string")),
    }
}

/// `{url, method?: GET|POST, body?: string, content_type?}` → `{status, content_type, location?,
/// body}`.
pub fn fetch(params: &Value, hosts: &[String]) -> Result<Value, String> {
    let url = params["url"].as_str().ok_or("\"url\" is missing")?;
    allowed(url, hosts)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .save_redirect_history(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent("Taunus-Skill/1.0")
        .build()
        .into();
    let r = match text(params, "method", "GET")? {
        "GET" => agent.get(url).call(),
        "POST" => {
            let body = text(params, "body", "")?;
            if body.len() > MAX_SEND {
                return Err("the body is longer than 64 KB".into());
            }
            let ct = text(params, "content_type", "application/json")?;
            agent.post(url).header("Content-Type", ct).send(body)
        }
        m => return Err(format!("method {m} is not offered (GET or POST)")),
    };
    let mut r = r.map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    let header =
        |k: &str| r.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (content_type, location) = (header("content-type"), header("location"));
    let body = r
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
        .map_err(|e| format!("reading the answer: {e}"))?;
    let body = String::from_utf8_lossy(&body);
    let mut out = json!({"status": status, "content_type": content_type, "body": body});
    if !location.is_empty() {
        out["location"] = json!(location);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_listed_hosts_over_https() {
        let hosts = vec!["api.open-meteo.com".to_string()];
        assert!(allowed("https://api.open-meteo.com/v1/forecast?x=1", &hosts).is_ok());
        assert!(allowed("https://API.open-meteo.com", &hosts).is_ok());
        for bad in [
            "http://api.open-meteo.com/",
            "https://evil.example/",
            "https://x.api.open-meteo.com/",
            "https://api.open-meteo.com.evil.example/",
            "https://api.open-meteo.com:8443/",
            "https://user@api.open-meteo.com/",
            "https://evil.example@api.open-meteo.com/",
            "https://[::1]/",
            "file:///etc/passwd",
            "https://",
        ] {
            assert!(allowed(bad, &hosts).is_err(), "{bad}");
        }
        assert!(
            fetch(&json!({"url": "https://evil.example/"}), &hosts).is_err(),
            "refused before any request"
        );
    }

    #[test]
    fn fields_of_the_wrong_type_are_refused() {
        let hosts = vec!["a.example".to_string()];
        for (key, v) in [("method", json!(1)), ("body", json!({})), ("content_type", json!([]))] {
            let mut p = json!({"url": "https://a.example/", "method": "POST"});
            p[key] = v;
            let e = fetch(&p, &hosts).unwrap_err();
            assert!(e.contains(&format!("\"{key}\" must be a string")), "{e}");
        }
    }
}
