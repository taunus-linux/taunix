//! What the app shows: the events, the chosen day and the sync status, on the UI thread.
use chrono::{Datelike, Duration as Days, Local, NaiveDate, TimeZone};
use serde::Deserialize;
use std::cell::RefCell;

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Ev {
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

pub struct State {
    pub selected: NaiveDate,
    pub month: NaiveDate, // first of the shown month
    pub events: Vec<Ev>,
    pub has_accounts: bool,
    pub online: bool,
    pub syncing: bool,
    pub status: String,
    /// the status is one that needs the user
    pub problem: bool,
}

thread_local! {
    pub static ST: RefCell<State> = RefCell::new(State {
        selected: today(),
        month: first(today()),
        events: vec![],
        has_accounts: true,
        online: true,
        syncing: false,
        problem: false,
        status: String::new(),
    });
}

pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub fn first(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap()
}

pub fn midnight(d: NaiveDate) -> i64 {
    Local
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}

/// The Monday the month grid of `month` starts on.
pub fn grid_start(month: NaiveDate) -> NaiveDate {
    month - Days::days(month.weekday().num_days_from_monday() as i64)
}

pub fn on_day(e: &Ev, d: NaiveDate) -> bool {
    let (a, b) = (midnight(d), midnight(d + Days::days(1)));
    e.start_ms < b && e.end_ms > a
}

/// Selects `d` and shows its month.
pub fn choose(d: NaiveDate) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.selected = d;
        st.month = first(d);
    });
}

/// The events of an accountsd `events` reply.
pub fn parse_events(v: &serde_json::Value) -> Result<Vec<Ev>, serde_json::Error> {
    Vec::<Ev>::deserialize(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_events_are_an_error_not_an_empty_list() {
        let ok = serde_json::json!([{"title": "a", "start_ms": 1, "end_ms": 2}]);
        assert_eq!(parse_events(&ok).unwrap().len(), 1);
        assert!(parse_events(&serde_json::json!([{"title": "a"}])).is_err());
        assert!(parse_events(&serde_json::json!("nope")).is_err());
    }

    #[test]
    fn grid_starts_on_a_monday() {
        let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        assert_eq!(grid_start(d(12, 1)), d(11, 30));
        assert_eq!(grid_start(d(6, 1)), d(6, 1));
    }
}
