//! Taunus accounts: the online services the device talks to, kept by `taunus-accountsd`.
//!
//! | kind | what | sign-in |
//! |---|---|---|
//! | `icloud` | iCloud calendars (CalDAV) | Apple ID + app-specific password |
//! | `caldav` | any CalDAV server | URL, user, password |
//! | `google` | Google Calendar (read-only) | Google sign-in in the browser widget (OAuth) |
//! | `ics` | any calendar link (.ics) | URL |
//! | `microsoft` | Outlook / Exchange Online | Microsoft Graph, device code (code on the phone) |
//! | `homeassistant` | Home Assistant | URL + long-lived access token |
//! | `claude` | Claude (Anthropic API) | API key |
//! | `ollama` | an Ollama model server | URL (debug builds also find one: [`ollama`]) |
//!
//! Google calendars come through the Google Calendar API ([`google`]). Accounts added before that,
//! with a calendar's private iCal link in `url` and no sign-in, keep working that way.
//!
//! Stored in $XDG_CONFIG_HOME/taunus/accounts.json (mode 600). Secrets never leave the daemon:
//! clients only get [`Account::public`].
taunus_i18n::load!();

pub mod assist;
pub mod dav;
mod fetch;
pub mod google;
pub mod graph;
mod http;
pub mod ics;
#[doc(hidden)]
pub mod json_file;
mod model;
pub mod ollama;
mod store;

pub(crate) use fetch::per_calendar;
pub use fetch::{merge_cals, sync, window, Fetched, DAY_MS};
pub use http::{
    agent, base64, basic, clean_url, host, net_text, now_ms, socket, status_text, urlencode,
};
pub use model::{Account, Cal, Event};
pub use store::{Clients, Store};

pub const KINDS: &[&str] =
    &["icloud", "google", "microsoft", "caldav", "ics", "homeassistant", "claude", "ollama"];
