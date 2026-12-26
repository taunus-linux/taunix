//! The calendar list and the events of each calendar.
use super::tokens::{access, get};
use super::{Client, Endpoints};
use crate::{merge_cals, urlencode, Account, Cal, Event};
use chrono::{DateTime, NaiveDate};
use serde_json::Value;

fn cals(v: &Value) -> Vec<Cal> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["deleted"].as_bool() != Some(true) && c["id"].as_str().is_some())
        .map(|c| Cal {
            id: c["id"].as_str().unwrap_or("").into(),
            name: c["summaryOverride"]
                .as_str()
                .or(c["summary"].as_str())
                .unwrap_or("Calendar")
                .into(),
            color: c["backgroundColor"].as_str().unwrap_or("").into(),
            // what the user has switched on in Google Calendar
            on: c["selected"].as_bool() == Some(true),
        })
        .collect()
}

fn when(v: &Value) -> Option<(i64, bool)> {
    if let Some(s) = v["dateTime"].as_str() {
        return DateTime::parse_from_rfc3339(s).ok().map(|d| (d.timestamp_millis(), false));
    }
    let d = NaiveDate::parse_from_str(v["date"].as_str()?, "%Y-%m-%d").ok()?;
    crate::ics::when(&icalendar::DatePerhapsTime::Date(d))
}

/// The events of one `events.list` answer.
fn events(v: &Value, cal: &str) -> Vec<Event> {
    v["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["status"].as_str() != Some("cancelled"))
        .filter_map(|e| {
            let (start, all_day) = when(&e["start"])?;
            let (mut end, _) = when(&e["end"]).unwrap_or((start, all_day));
            if end <= start {
                end = start + if all_day { crate::DAY_MS } else { 0 };
            }
            Some(Event {
                cal: cal.into(),
                uid: e["id"].as_str().unwrap_or("").into(),
                title: e["summary"].as_str().filter(|s| !s.is_empty()).unwrap_or("Busy").into(),
                location: e["location"].as_str().unwrap_or("").lines().next().unwrap_or("").into(),
                start_ms: start,
                end_ms: end,
                all_day,
                ..Default::default()
            })
        })
        .collect()
}

fn rfc3339(ms: i64) -> String {
    chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

pub fn sync(
    ag: &ureq::Agent,
    ep: &Endpoints,
    client: &Client,
    a: &mut Account,
    from: i64,
    to: i64,
) -> Result<crate::Fetched, String> {
    let token = access(ag, ep, client, a)?;
    // the calendars (paged)
    let mut found = vec![];
    let mut page: Option<String> = None;
    loop {
        let mut url =
            format!("{}/users/me/calendarList?minAccessRole=reader&maxResults=250", ep.api);
        if let Some(p) = &page {
            url += &format!("&pageToken={}", urlencode(p));
        }
        let v = get(ag, &token, &url)?;
        found.extend(cals(&v));
        match v["nextPageToken"].as_str() {
            Some(p) => page = Some(p.to_string()),
            None => break,
        }
    }
    merge_cals(a, found);
    Ok(crate::per_calendar(a, |c| {
        let mut out = vec![];
        let mut page: Option<String> = None;
        loop {
            let mut url = format!(
                "{}/calendars/{}/events?singleEvents=true&orderBy=startTime&maxResults=250&\
                    timeMin={}&timeMax={}&\
                    fields=nextPageToken,items(id,status,summary,location,start,end)",
                ep.api,
                urlencode(&c.id),
                urlencode(&rfc3339(from)),
                urlencode(&rfc3339(to)),
            );
            if let Some(p) = &page {
                url += &format!("&pageToken={}", urlencode(p));
            }
            let v = get(ag, &token, &url)?;
            out.extend(events(&v, &c.id));
            match v["nextPageToken"].as_str() {
                Some(p) => page = Some(p.to_string()),
                None => break,
            }
        }
        Ok(out)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn calendars_of_the_list() {
        let v = json!({"items":[
            {"id":"me@x.org","summary":"me@x.org","backgroundColor":"#9fe1e7",
                "selected":true,"primary":true},
            {"id":"fam","summary":"Family","summaryOverride":"Us","selected":true},
            {"id":"holidays","summary":"Holidays"},
            {"id":"gone","deleted":true}]});
        let c = cals(&v);
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].color.as_str(), c[0].on), ("#9fe1e7", true));
        assert_eq!(c[1].name, "Us");
        assert!(!c[2].on);
    }

    #[test]
    fn events_of_the_list() {
        let v = json!({"items":[
            {"id":"a","summary":"Standup","location":"Room 1\nFloor 2",
                "start":{"dateTime":"2026-11-24T09:30:00+01:00"},
                "end":{"dateTime":"2026-11-24T10:00:00+01:00"}},
            {"id":"b","summary":"Holiday",
                "start":{"date":"2026-12-24"},"end":{"date":"2026-12-26"}},
            {"id":"c","status":"cancelled","summary":"Nope",
                "start":{"dateTime":"2026-11-24T09:30:00Z"},
                "end":{"dateTime":"2026-11-24T10:00:00Z"}},
            {"id":"d","start":{"dateTime":"2026-11-25T09:30:00Z"},
                "end":{"dateTime":"2026-11-25T10:00:00Z"}}]});
        let e = events(&v, "cal");
        assert_eq!(e.len(), 3);
        assert_eq!(
            e[0].start_ms,
            DateTime::parse_from_rfc3339("2026-11-24T08:30:00Z").unwrap().timestamp_millis()
        );
        assert_eq!(
            (e[0].end_ms - e[0].start_ms, e[0].location.as_str(), e[0].all_day),
            (30 * 60_000, "Room 1", false)
        );
        assert!(e[1].all_day);
        assert_eq!(
            e[1].end_ms - e[1].start_ms,
            2 * crate::DAY_MS,
            "two days (the end date is not included)"
        );
        assert_eq!(e[2].title, "Busy");
        assert_eq!(e[0].cal, "cal");
    }
}
