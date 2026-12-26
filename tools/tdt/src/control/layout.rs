//! The keyboard layout of this computer, sent along so the device types what the keys say.
use std::process::Command;

/// (layout, variant) of this computer: `--layout` wins, then the XKB environment, then the X11
/// settings.
pub fn host_layout(explicit: Option<&str>) -> (String, String) {
    if let Some(s) = explicit {
        return split(s);
    }
    if let Ok(l) = std::env::var("XKB_DEFAULT_LAYOUT") {
        return (l, std::env::var("XKB_DEFAULT_VARIANT").unwrap_or_default());
    }
    let ctl = Command::new("localectl")
        .arg("status")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let field = |name: &str| {
        ctl.as_deref()
            .and_then(|t| t.lines().find_map(|l| l.trim().strip_prefix(name)))
            .map(|v| v.trim().trim_start_matches(':').trim().to_string())
            .filter(|v| !v.is_empty() && v != "(unset)")
    };
    // a list like `de,us` is fine: xkb takes the first group
    (field("X11 Layout").unwrap_or_else(|| "us".into()), field("X11 Variant").unwrap_or_default())
}

fn split(s: &str) -> (String, String) {
    match s.split_once(':') {
        Some((l, v)) => (l.to_string(), v.to_string()),
        None => (s.to_string(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_option() {
        assert_eq!(split("de"), ("de".into(), String::new()));
        assert_eq!(split("us:intl"), ("us".into(), "intl".into()));
    }
}
