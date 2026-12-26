//! Small helpers for the HTTP services: the agent, errors in words, encodings and URLs.
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-accountsd.sock")
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .allow_non_standard_methods(true)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .user_agent("Taunus/1.0")
        .build()
        .into()
}

/// HTTP failure in words a person can act on.
pub fn status_text(code: u16) -> String {
    match code {
        401 | 403 => taunus_i18n::t!("accounts.refused"),
        404 => taunus_i18n::t!("accounts.not-found"),
        429 => taunus_i18n::t!("accounts.busy"),
        500..=599 => taunus_i18n::t!("accounts.server-problem", code),
        _ => taunus_i18n::t!("accounts.unexpected", code),
    }
}

pub fn net_text(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => taunus_i18n::t!("accounts.no-answer"),
        ureq::Error::HostNotFound => taunus_i18n::t!("accounts.host-not-found"),
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => {
            taunus_i18n::t!("accounts.unreachable")
        }
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => taunus_i18n::t!("accounts.tls-failed"),
        other => taunus_i18n::t!("accounts.network-error", other),
    }
}

pub fn basic(user: &str, pass: &str) -> String {
    format!("Basic {}", base64(format!("{user}:{pass}").as_bytes()))
}

pub fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

pub fn urlencode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

pub fn host(url: &str) -> &str {
    let r = url.split("://").nth(1).unwrap_or(url);
    r.split(['/', ':']).next().unwrap_or(r)
}

/// `webcal://` → `https://`, trims spaces
pub fn clean_url(u: &str) -> String {
    let u = u.trim();
    match u.strip_prefix("webcal://") {
        Some(r) => format!("https://{r}"),
        None if !u.contains("://") && !u.is_empty() => format!("https://{u}"),
        None => u.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b64() {
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
    }

    #[test]
    fn urls() {
        assert_eq!(clean_url(" webcal://x.org/a.ics "), "https://x.org/a.ics");
        assert_eq!(clean_url("x.org"), "https://x.org");
        assert_eq!(urlencode("a b&c"), "a%20b%26c");
        assert_eq!(host("https://cal.x.org:8443/a.ics"), "cal.x.org");
    }
}
