//! Checking a new account's sign-in in a thread.
use crate::{Daemon, Ev};
use serde_json::Value;
use taunus_accounts::*;

impl Daemon {
    pub(crate) fn check(&mut self, cid: u64, req: Value, a: Account) {
        let tx = self.tx.clone();
        let clients = self.store.clients();
        std::thread::spawn(move || {
            let r = checked(a, &clients);
            let _ = tx.send(Ev::Checked(cid, req, r));
        });
    }
}

/// The account as it is to be stored (name and address filled in), if the service accepts it.
fn checked(mut a: Account, clients: &Clients) -> Result<Account, String> {
    if !KINDS.contains(&a.kind.as_str()) {
        return Err("Unknown account type.".into());
    }
    match a.kind.as_str() {
        "homeassistant" => check_home(&mut a)?,
        "ollama" => check_ollama(&mut a)?,
        "claude" => {
            assist::claude_check(&a.secret)?;
            if a.name.is_empty() {
                a.name = "Claude".into();
            }
        }
        "microsoft" | "google" => return Err("Use the sign-in.".into()),
        _ => check_calendar(&mut a, clients)?,
    }
    Ok(a)
}

fn check_home(a: &mut Account) -> Result<(), String> {
    a.url = clean_url(&a.url).trim_end_matches('/').to_string();
    let name = assist::ha_check(&agent(), &a.url, &a.secret)?;
    if a.name.is_empty() {
        a.name = name;
    }
    Ok(())
}

fn check_ollama(a: &mut Account) -> Result<(), String> {
    // debug builds: no address = the computer (found again whenever it changes)
    a.url = if taunus_core::DEBUG_BUILD && matches!(a.url.trim(), "" | ollama::AUTO) {
        ollama::AUTO.into()
    } else {
        ollama::clean(&a.url)?
    };
    let (_, pick) = ollama::check(&ollama::resolve(&a.url)?)?;
    if a.model.is_empty() {
        a.model = pick;
    }
    if a.name.is_empty() {
        a.name = if a.url == ollama::AUTO {
            "This computer".into()
        } else {
            a.url.split("://").nth(1).unwrap_or(&a.url).to_string()
        };
    }
    Ok(())
}

fn check_calendar(a: &mut Account, clients: &Clients) -> Result<(), String> {
    let (from, to) = window(now_ms());
    taunus_accounts::sync(a, clients, from, to)?;
    if a.name.is_empty() {
        a.name = match a.kind.as_str() {
            "icloud" | "caldav" => a.user.clone(),
            _ => a.calendars.first().map(|c| c.name.clone()).unwrap_or_else(|| "Calendar".into()),
        };
    }
    Ok(())
}
