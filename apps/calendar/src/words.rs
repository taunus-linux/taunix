//! Dates in the system's language (chrono names days and months in English only).
use chrono::{Datelike, NaiveDate};
use taunus_i18n::t;

pub fn weekday(d: NaiveDate) -> String {
    match d.weekday().num_days_from_monday() {
        0 => t!("calendar.long-mon"),
        1 => t!("calendar.long-tue"),
        2 => t!("calendar.long-wed"),
        3 => t!("calendar.long-thu"),
        4 => t!("calendar.long-fri"),
        5 => t!("calendar.long-sat"),
        _ => t!("calendar.long-sun"),
    }
}

fn month(d: NaiveDate) -> String {
    match d.month() {
        1 => t!("calendar.month-jan"),
        2 => t!("calendar.month-feb"),
        3 => t!("calendar.month-mar"),
        4 => t!("calendar.month-apr"),
        5 => t!("calendar.month-may"),
        6 => t!("calendar.month-jun"),
        7 => t!("calendar.month-jul"),
        8 => t!("calendar.month-aug"),
        9 => t!("calendar.month-sep"),
        10 => t!("calendar.month-oct"),
        11 => t!("calendar.month-nov"),
        _ => t!("calendar.month-dec"),
    }
}

fn short_month(d: NaiveDate) -> String {
    match d.month() {
        1 => t!("calendar.short-jan"),
        2 => t!("calendar.short-feb"),
        3 => t!("calendar.short-mar"),
        4 => t!("calendar.short-apr"),
        5 => t!("calendar.short-may"),
        6 => t!("calendar.short-jun"),
        7 => t!("calendar.short-jul"),
        8 => t!("calendar.short-aug"),
        9 => t!("calendar.short-sep"),
        10 => t!("calendar.short-oct"),
        11 => t!("calendar.short-nov"),
        _ => t!("calendar.short-dec"),
    }
}

/// "Wednesday, 26 November"
pub fn date(d: NaiveDate) -> String {
    t!("calendar.date", weekday(d), d.day(), month(d))
}

/// "Wednesday, 26 November 2027"
pub fn date_with_year(d: NaiveDate) -> String {
    t!("calendar.date-year", weekday(d), d.day(), month(d), d.year())
}

/// "November 2026"
pub fn month_and_year(d: NaiveDate) -> String {
    t!("calendar.month-year", month(d), d.year())
}

/// "26 Nov"
pub fn short_date(d: NaiveDate) -> String {
    t!("calendar.day-month", d.day(), short_month(d))
}
