//! What is typed into the address bar.

/// What the address bar means: a URL, a host, or words to search for.
pub fn normalize(input: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return "about:blank".into();
    }
    let has_scheme =
        ["http://", "https://", "about:", "file://", "data:"].iter().any(|s| t.starts_with(s));
    if has_scheme {
        return t.to_string();
    }
    let hostish =
        !t.contains(' ') && (t.contains('.') || t.starts_with("localhost")) && !t.ends_with('.');
    if hostish {
        return format!("https://{t}");
    }
    let q: String = t
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://duckduckgo.com/?q={q}")
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn address_bar() {
        assert_eq!(normalize("example.com"), "https://example.com");
        assert_eq!(normalize("http://a.b/c"), "http://a.b/c");
        assert_eq!(normalize("weather berlin"), "https://duckduckgo.com/?q=weather+berlin");
        assert_eq!(normalize("c++ & rust"), "https://duckduckgo.com/?q=c%2B%2B+%26+rust");
        assert_eq!(normalize("localhost:8080"), "https://localhost:8080");
        assert_eq!(normalize(""), "about:blank");
    }
}
