//! Syncing one calendar account, whatever its kind.
use crate::{
    agent, clean_url, dav, google, graph, host, ics, now_ms, Account, Cal, Clients, Event,
};

pub const DAY_MS: i64 = 86_400_000;

/// The span kept in the cache: a week back, two months ahead.
pub fn window(now: i64) -> (i64, i64) {
    (now - 7 * DAY_MS, now + 62 * DAY_MS)
}

/// Events of a sync, and the calendars that could not be read (id, error): their cached events
/// stay.
#[derive(Debug, Default)]
pub struct Fetched {
    pub events: Vec<Event>,
    pub failed: Vec<(String, String)>,
}

/// Reads each calendar that is on with `read`; one that fails is noted and the others are still
/// read.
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
/// Updates `a.calendars` (keeping the on/off choice) and returns the events. Fails when no calendar
/// could be read.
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
}
