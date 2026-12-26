//! Taunus accounts: the online services the device talks to, kept by `taunus-accountsd`.
//!
//! | kind            | what                         | sign-in                                   |
//! |-----------------|------------------------------|-------------------------------------------|
//! | `icloud`        | iCloud calendars (CalDAV)    | Apple ID + app-specific password          |
//! | `caldav`        | any CalDAV server            | URL, user, password                       |
//! | `google`        | Google Calendar (read-only)  | Google sign-in in the browser widget (OAuth, Calendar API) |
//! | `ics`           | any calendar link (.ics)     | URL                                       |
//! | `microsoft`     | Outlook / Exchange Online    | Microsoft Graph, device code (code on the phone) |
//! | `homeassistant` | Home Assistant               | URL + long-lived access token             |
//! | `claude`        | Claude (Anthropic API)       | API key                                   |
//! | `ollama`        | an Ollama model server       | URL (debug builds also find one: [`ollama`]) |
//!
//! Google calendars come through the Google Calendar API ([`google`]). Accounts added before that, with a
//! calendar's private iCal link in `url` and no sign-in, keep working that way.
//!
//! Stored in $XDG_CONFIG_HOME/taunus/accounts.json (mode 600). Secrets never leave the daemon:
//! clients only get [`Account::public`].
taunus_i18n::load!();
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub mod assist;
pub mod dav;
pub mod google;
pub mod graph;
pub mod ics;
pub mod ollama;

pub const KINDS: &[&str] =
    &["icloud", "google", "microsoft", "caldav", "ics", "homeassistant", "claude", "ollama"];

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

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Store {
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// Azure app (public client, device code allowed) used for Microsoft sign-in;
    /// TAUNUS_MS_CLIENT_ID overrides it
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub microsoft_client_id: String,
    #[serde(default)]
    pub next_id: u64,
    /// the user removed the Ollama account found on the computer: not added again (debug builds)
    #[serde(default)]
    pub ollama_auto_off: bool,
}

impl Store {
    pub fn file() -> std::path::PathBuf {
        taunus_core::paths::config_dir().join("accounts.json")
    }

    pub fn load() -> Store {
        std::fs::read(Self::file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let p = Self::file();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let _ = taunus_core::paths::write_atomic(&p, &b, Some(0o600));
        }
    }

    pub fn add(&mut self, mut a: Account) -> u64 {
        self.next_id = self.next_id.max(self.accounts.iter().map(|a| a.id).max().unwrap_or(0)) + 1;
        a.id = self.next_id;
        self.accounts.push(a);
        self.next_id
    }

    pub fn get(&mut self, id: u64) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    /// The Ollama account to use: one the user typed in before the one found on the computer.
    pub fn ollama(&self) -> Option<&Account> {
        let mut o: Vec<&Account> = self.accounts.iter().filter(|a| a.kind == "ollama").collect();
        o.sort_by_key(|a| a.url == ollama::AUTO);
        o.first().copied()
    }

    pub fn of_kind(&self, kind: &str) -> Option<&Account> {
        self.accounts
            .iter()
            .find(|a| a.kind == kind && (!a.secret.is_empty() || !a.refresh.is_empty()))
    }

    pub fn ms_client_id(&self) -> String {
        std::env::var("TAUNUS_MS_CLIENT_ID")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.microsoft_client_id.clone())
    }

    pub fn clients(&self) -> Clients {
        Clients { microsoft: self.ms_client_id(), google: google::Client::built_in() }
    }
}

/// The app registrations needed to sign in to services.
#[derive(Clone, Debug, Default)]
pub struct Clients {
    pub microsoft: String,
    pub google: google::Client,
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

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-accountsd.sock")
}

pub const DAY_MS: i64 = 86_400_000;

/// The span kept in the cache: a week back, two months ahead.
pub fn window(now: i64) -> (i64, i64) {
    (now - 7 * DAY_MS, now + 62 * DAY_MS)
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

/// Events of a sync, and the calendars that could not be read (id, error): their cached events stay.
#[derive(Debug, Default)]
pub struct Fetched {
    pub events: Vec<Event>,
    pub failed: Vec<(String, String)>,
}

/// Reads each calendar that is on with `read`; one that fails is noted and the others are still read.
pub(crate) fn per_calendar(
    a: &Account,
    mut read: impl FnMut(&Cal) -> Result<Vec<Event>, String>,
) -> Fetched {
    let mut f = Fetched::default();
    for c in a.calendars.iter().filter(|c| c.on) {
        match read(c) {
            Ok(ev) => f.events.extend(ev),
            Err(e) => {
                eprintln!("taunus-accountsd: {}: {e}", c.name);
                f.failed.push((c.id.clone(), e));
            }
        }
    }
    f
}

/// Fetches the calendars of a calendar account (discovery included) and all events in the window.
/// Updates `a.calendars` (keeping the on/off choice) and returns the events. Fails when no calendar could be read.
pub fn sync(a: &mut Account, clients: &Clients, from: i64, to: i64) -> Result<Fetched, String> {
    let ag = agent();
    let Fetched { mut events, failed } = match a.kind.as_str() {
        "icloud" | "caldav" => dav::sync(&ag, a, from, to)?,
        "google" if !a.is_legacy_google() => {
            google::sync(&ag, &google::Endpoints::google(), &clients.google, a, from, to)?
        }
        // a Google calendar added by its private iCal link
        "google" | "ics" => {
            let url = clean_url(&a.url);
            let text = ics::fetch(&ag, &url)?;
            let name = ics::calendar_name(&text)
                .or_else(|| Some(a.name.clone()).filter(|n| !n.is_empty()))
                .unwrap_or_else(|| {
                    if a.kind == "google" {
                        "Google Calendar".into()
                    } else {
                        host(&url).to_string()
                    }
                });
            merge_cals(a, vec![Cal { id: url.clone(), name, color: String::new(), on: true }]);
            if a.calendars.first().map(|c| c.on) == Some(false) {
                Fetched::default()
            } else {
                let mut ev = ics::events(&text, from, to);
                ev.iter_mut().for_each(|e| e.cal = url.clone());
                Fetched { events: ev, failed: vec![] }
            }
        }
        "microsoft" => graph::sync(&ag, a, &clients.microsoft, from, to)?,
        _ => return Ok(Fetched::default()),
    };
    let on = a.calendars.iter().filter(|c| c.on).count();
    if on > 0 && failed.len() == on {
        return Err(failed.into_iter().next().map(|f| f.1).unwrap_or_default());
    }
    for e in &mut events {
        e.account = a.id;
        if let Some(c) = a.calendars.iter().find(|c| c.id == e.cal) {
            e.color = c.color.clone();
            e.cal_name = c.name.clone();
        }
    }
    a.status = match failed.len() {
        0 => String::new(),
        _ => {
            let names: Vec<&str> = failed
                .iter()
                .filter_map(|(id, _)| a.calendars.iter().find(|c| c.id == *id))
                .map(|c| c.name.as_str())
                .collect();
            taunus_i18n::t!("accounts.could-not-load", names.join(", "))
        }
    };
    a.synced_ms = now_ms();
    Ok(Fetched { events, failed })
}

/// Replaces the calendar list with `found`, keeping each one's on/off choice.
pub fn merge_cals(a: &mut Account, mut found: Vec<Cal>) {
    for c in &mut found {
        if let Some(old) = a.calendars.iter().find(|o| o.id == c.id) {
            c.on = old.on;
        }
    }
    a.calendars = found;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_failing_calendar_does_not_stop_the_others() {
        let cal = |id: &str, on: bool| Cal {
            id: id.into(),
            name: id.to_uppercase(),
            color: String::new(),
            on,
        };
        let a = Account {
            calendars: vec![cal("a", true), cal("b", true), cal("c", false)],
            ..Default::default()
        };
        let f = per_calendar(&a, |c| {
            if c.id == "b" {
                Err("403".into())
            } else {
                Ok(vec![Event { cal: c.id.clone(), ..Default::default() }])
            }
        });
        assert_eq!(f.events.len(), 1);
        assert_eq!(f.failed, vec![("b".to_string(), "403".to_string())]);
    }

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

    #[test]
    fn public_hides_secrets() {
        let a = Account { kind: "claude".into(), secret: "sk-123".into(), ..Default::default() };
        let v = a.public();
        assert!(!v.to_string().contains("sk-123"));
        assert_eq!(v["has_secret"], true);
    }
}
