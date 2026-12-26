//! iCalendar (RFC 5545) text → [`Event`]s in a time span, recurring events expanded.
use crate::Event;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use icalendar::{Calendar, CalendarDateTime, Component, DatePerhapsTime, EventLike};
use std::collections::HashSet;

pub fn fetch(ag: &ureq::Agent, url: &str) -> Result<String, String> {
    let mut r = ag.get(url).call().map_err(|e| crate::net_text(&e))?;
    if !r.status().is_success() {
        return Err(crate::status_text(r.status().as_u16()));
    }
    let text = r
        .body_mut()
        .with_config()
        .limit(32 << 20)
        .read_to_string()
        .map_err(|e| crate::net_text(&e))?;
    if !text.contains("BEGIN:VCALENDAR") {
        return Err(taunus_i18n::t!("accounts.not-a-calendar"));
    }
    Ok(text)
}

pub fn calendar_name(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("X-WR-CALNAME:"))
        .map(|s| s.trim().replace("\\,", ","))
        .filter(|s| !s.is_empty())
}

fn local_ms(n: NaiveDateTime) -> i64 {
    Local
        .from_local_datetime(&n)
        .earliest()
        .map(|d| d.timestamp_millis())
        .unwrap_or_else(|| n.and_utc().timestamp_millis())
}

fn day_ms(d: NaiveDate) -> i64 {
    local_ms(d.and_hms_opt(0, 0, 0).unwrap())
}

/// (ms, all-day)
pub fn when(d: &DatePerhapsTime) -> Option<(i64, bool)> {
    match d {
        DatePerhapsTime::Date(d) => Some((day_ms(*d), true)),
        DatePerhapsTime::DateTime(c) => Some((
            match c {
                CalendarDateTime::Floating(n) => local_ms(*n),
                other => {
                    other.try_into_utc().map(|u| u.timestamp_millis()).or_else(|| match other {
                        // unknown TZID (e.g. a Windows zone name): read it as local time
                        CalendarDateTime::WithTimezone { date_time, .. } => {
                            Some(local_ms(*date_time))
                        }
                        _ => None,
                    })?
                }
            },
            false,
        )),
    }
}

fn unescape(s: &str) -> String {
    s.replace("\\n", " ")
        .replace("\\N", " ")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
        .trim()
        .to_string()
}

/// All events of `text` that overlap [from, to).
pub fn events(text: &str, from: i64, to: i64) -> Vec<Event> {
    let cal: Calendar = match text.parse() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("taunus-accountsd: ics: {e}");
            return vec![];
        }
    };
    let mut out = vec![];
    // moved/changed single occurrences replace the generated ones
    let mut moved: HashSet<(String, i64)> = HashSet::new();
    for ev in cal.calendar_events() {
        if let (Some(uid), Some(rid)) = (ev.get_uid(), ev.get_recurrence_id()) {
            if let Some((ms, _)) = when(&rid) {
                moved.insert((uid.to_string(), ms));
            }
        }
    }
    for ev in cal.calendar_events() {
        if ev.property_value("STATUS") == Some("CANCELLED") {
            continue;
        }
        let Some((start, all_day)) = ev.get_start().as_ref().and_then(when) else { continue };
        let end = ev.get_end().as_ref().and_then(when).map(|(e, _)| e).filter(|e| *e > start);
        let len = end.map(|e| e - start).unwrap_or(if all_day { crate::DAY_MS } else { 3_600_000 });
        let uid = ev.get_uid().unwrap_or("").to_string();
        let base = Event {
            uid: uid.clone(),
            title: unescape(
                &ev.get_summary().map_or_else(|| taunus_i18n::t!("accounts.event"), str::to_string),
            ),
            location: unescape(ev.get_location().unwrap_or("")),
            all_day,
            start_ms: start,
            end_ms: start + len,
            ..Default::default()
        };
        let recurring = ev.property_value("RRULE").is_some() && ev.get_recurrence_id().is_none();
        if !recurring {
            if start < to && start + len > from {
                out.push(base);
            }
            continue;
        }
        let tz = |ms: i64| {
            DateTime::<Utc>::from_timestamp_millis(ms)
                .unwrap_or_default()
                .with_timezone(&icalendar::Tz::UTC)
        };
        let set = match ev.get_recurrence() {
            Ok(s) => s.after(tz(from - len)).before(tz(to)),
            Err(e) => {
                eprintln!("taunus-accountsd: rrule {uid}: {e}");
                continue;
            }
        };
        for d in set.all(1000).dates {
            let s = d.timestamp_millis();
            if moved.contains(&(uid.clone(), s)) {
                continue;
            }
            out.push(Event { start_ms: s, end_ms: s + len, ..base.clone() });
        }
    }
    out.sort_by_key(|e| e.start_ms);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICS: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:test\r\nX-WR-CALNAME:Family\r\n\
BEGIN:VEVENT\r\nUID:one\r\nDTSTAMP:20261101T000000Z\r\nDTSTART:20261125T090000Z\r\nDTEND:20261125T100000Z\r\nSUMMARY:Dentist\\, Dr. Lee\r\nLOCATION:Main St\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:week\r\nDTSTAMP:20261101T000000Z\r\nDTSTART:20261102T170000Z\r\nDTEND:20261102T180000Z\r\nRRULE:FREQ=WEEKLY;COUNT=10\r\nEXDATE:20261116T170000Z\r\nSUMMARY:Choir\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:week\r\nDTSTAMP:20261101T000000Z\r\nRECURRENCE-ID:20261123T170000Z\r\nDTSTART:20261123T190000Z\r\nDTEND:20261123T200000Z\r\nSUMMARY:Choir (late)\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:day\r\nDTSTAMP:20261101T000000Z\r\nDTSTART;VALUE=DATE:20261126\r\nDTEND;VALUE=DATE:20261127\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:tz\r\nDTSTAMP:20261101T000000Z\r\nDTSTART;TZID=Europe/Berlin:20261127T080000\r\nDTEND;TZID=Europe/Berlin:20261127T083000\r\nSUMMARY:Call\r\nEND:VEVENT\r\n\
END:VCALENDAR\r\n";

    fn ms(s: &str) -> i64 {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
    }

    #[test]
    fn parses_and_expands() {
        assert_eq!(calendar_name(ICS).as_deref(), Some("Family"));
        let ev = events(ICS, ms("2026-11-01T00:00:00Z"), ms("2026-12-01T00:00:00Z"));
        let titles: Vec<_> = ev.iter().map(|e| (e.title.as_str(), e.start_ms)).collect();
        // weekly: 2, 9, (16 excluded), 23 moved, 30
        let choir: Vec<_> = ev.iter().filter(|e| e.uid == "week").map(|e| e.start_ms).collect();
        assert_eq!(
            choir,
            vec![
                ms("2026-11-02T17:00:00Z"),
                ms("2026-11-09T17:00:00Z"),
                ms("2026-11-23T19:00:00Z"),
                ms("2026-11-30T17:00:00Z")
            ],
            "{titles:?}"
        );
        let d = ev.iter().find(|e| e.uid == "one").unwrap();
        assert_eq!(d.title, "Dentist, Dr. Lee");
        assert_eq!(d.location, "Main St");
        assert_eq!(d.end_ms - d.start_ms, 3_600_000);
        let h = ev.iter().find(|e| e.uid == "day").unwrap();
        assert!(h.all_day);
        assert_eq!(h.end_ms - h.start_ms, crate::DAY_MS);
        let c = ev.iter().find(|e| e.uid == "tz").unwrap();
        assert_eq!(c.start_ms, ms("2026-11-27T07:00:00Z"));
    }

    #[test]
    fn window_filters() {
        let ev = events(ICS, ms("2026-11-25T09:30:00Z"), ms("2026-11-25T09:45:00Z"));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].uid, "one");
    }
}
