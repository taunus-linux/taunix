//! Accounts, calendars and events: what is stored and sent to clients.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Cal {
    /// CalDAV collection URL, Graph calendar id or the .ics URL
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub color: String,
    #[serde(default = "yes")]
    pub on: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Account {
    pub id: u64,
    pub kind: String,
    /// what the user sees: the e-mail address, the server name, "Home"
    pub name: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub user: String,
    /// password, token or API key
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
    /// OAuth refresh token (Microsoft)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refresh: String,
    #[serde(default)]
    pub expires_ms: i64,
    /// Claude model
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    #[serde(default)]
    pub calendars: Vec<Cal>,
    /// "" = fine, else the last error in plain words
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub synced_ms: i64,
}

impl Account {
    /// what clients may see
    pub fn public(&self) -> serde_json::Value {
        let mut a = self.clone();
        a.secret.clear();
        a.refresh.clear();
        let mut v = serde_json::to_value(&a).unwrap_or_default();
        v["has_secret"] = (!self.secret.is_empty() || !self.refresh.is_empty()).into();
        v["services"] = self.services().into();
        v
    }

    pub fn services(&self) -> Vec<&'static str> {
        match self.kind.as_str() {
            "homeassistant" => vec!["home"],
            "claude" | "ollama" => vec!["assistant"],
            _ => vec!["calendar"],
        }
    }

    /// A Google calendar from its private iCal link (no sign-in)
    pub fn is_legacy_google(&self) -> bool {
        self.kind == "google" && self.refresh.is_empty() && !self.url.is_empty()
    }

    pub fn has_calendar(&self) -> bool {
        self.services().contains(&"calendar")
    }
}

/// One occurrence of an event (recurring events are expanded).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Event {
    pub account: u64,
    pub cal: String,
    pub uid: String,
    pub title: String,
    #[serde(default)]
    pub location: String,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub cal_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_hides_secrets() {
        let a = Account { kind: "claude".into(), secret: "sk-123".into(), ..Default::default() };
        let v = a.public();
        assert!(!v.to_string().contains("sk-123"));
        assert_eq!(v["has_secret"], true);
    }
}
