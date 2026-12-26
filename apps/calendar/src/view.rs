//! Turns the state into what the window's `Cal` global shows.
use crate::state::{grid_start, midnight, on_day, today, Ev, State, ST};
use crate::{Cal, CalendarWindow, Day, Item};
use chrono::{Datelike, Duration as Days, Local, NaiveDate, TimeZone};
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use taunus_i18n::{t, tn};

const AGENDA_DAYS: i64 = 28;

pub fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn hm(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default()
}

fn color(s: &str) -> Color {
    let h = s.trim_start_matches('#');
    match (h.len(), u32::from_str_radix(h.get(..6).unwrap_or(""), 16)) {
        (6.., Ok(v)) => Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8),
        _ => Color::from_rgb_u8(0xff, 0x7a, 0x8a),
    }
}

/// "Today", "Tomorrow", "Yesterday" or "Wednesday, 26 November"
fn day_name(d: NaiveDate) -> String {
    let t = today();
    match (d - t).num_days() {
        0 => t!("calendar.today"),
        1 => t!("calendar.tomorrow"),
        -1 => t!("calendar.yesterday"),
        _ if d.year() == t.year() => d.format("%A, %-d %B").to_string(),
        _ => d.format("%A, %-d %B %Y").to_string(),
    }
}

fn item(e: &Ev, d: NaiveDate, now: i64) -> Item {
    let (a, b) = (midnight(d), midnight(d + Days::days(1)));
    let (time, end) = if e.all_day || (e.start_ms <= a && e.end_ms >= b) {
        (t!("calendar.all-day"), String::new())
    } else if e.start_ms < a {
        (t!("calendar.until", hm(e.end_ms)), String::new())
    } else if e.end_ms > b {
        (hm(e.start_ms), t!("calendar.past-midnight"))
    } else {
        (hm(e.start_ms), hm(e.end_ms))
    };
    Item {
        header: false,
        day: Default::default(),
        time: time.into(),
        end: end.into(),
        title: e.title.clone().into(),
        place: e.location.clone().into(),
        calendar: e.cal_name.clone().into(),
        color: color(&e.color),
        now: !e.all_day && e.start_ms <= now && e.end_ms > now,
        past: e.end_ms <= now,
        first: false,
        last: false,
    }
}

/// The next event that has not ended, for the sidebar.
fn next_text(events: &[Ev], now: i64) -> String {
    // all-day events only once their day has not begun (today's would always be "now")
    let Some(e) = events
        .iter()
        .filter(|e| e.end_ms > now && (!e.all_day || e.start_ms > now))
        .min_by_key(|e| e.start_ms)
    else {
        return String::new();
    };
    if e.start_ms <= now {
        return t!("calendar.now-until", e.title, hm(e.end_ms));
    }
    let d =
        Local.timestamp_millis_opt(e.start_ms).single().map(|t| t.date_naive()).unwrap_or(today());
    let at = if e.all_day { String::new() } else { format!(" {}", hm(e.start_ms)) };
    let when = match (d - today()).num_days() {
        0 => t!("calendar.today-at", at),
        1 => t!("calendar.tomorrow-at", at),
        2..=6 => format!("{}{at}", d.format("%A")),
        _ => d.format("%-d %b").to_string(),
    };
    t!("calendar.title-when", e.title, when)
}

fn show_month(c: &Cal<'_>, st: &State, t: NaiveDate) {
    c.set_month_title(st.month.format("%B %Y").to_string().into());
    let start = grid_start(st.month);
    let days: Vec<Day> = (0..42)
        .map(|i| {
            let d = start + Days::days(i);
            let mut dots: Vec<Color> = vec![];
            for e in st.events.iter().filter(|e| on_day(e, d)) {
                let col = color(&e.color);
                if !dots.contains(&col) && dots.len() < 3 {
                    dots.push(col);
                }
            }
            Day {
                num: d.day() as i32,
                in_month: d.month() == st.month.month(),
                today: d == t,
                selected: d == st.selected,
                dots: ModelRc::new(VecModel::from(dots)),
            }
        })
        .collect();
    c.set_days(ModelRc::new(VecModel::from(days)));
}

fn show_day_header(c: &Cal<'_>, st: &State, t: NaiveDate) {
    let sel = st.selected;
    c.set_day_title(if sel == t {
        sel.format("%A, %-d %B").to_string().into()
    } else {
        day_name(sel).into()
    });
    let n = st.events.iter().filter(|e| on_day(e, sel)).count();
    let rel = match (sel - t).num_days() {
        0 => t!("calendar.today"),
        1 => t!("calendar.tomorrow"),
        -1 => t!("calendar.yesterday"),
        k if k > 1 => t!("calendar.in-days", k),
        k => t!("calendar.days-ago", -k),
    };
    let count = if n == 0 { t!("calendar.no-events") } else { tn!("calendar.events", n) };
    c.set_day_sub(format!("{rel} · {count}").into());
    c.set_showing_today(sel == t);
}

/// The events from the chosen day on, each day but the first under its heading.
fn agenda_items(st: &State, now: i64) -> Vec<Item> {
    let sel = st.selected;
    let mut agenda = vec![];
    for k in 0..AGENDA_DAYS {
        let d = sel + Days::days(k);
        let mut evs: Vec<&Ev> = st.events.iter().filter(|e| on_day(e, d)).collect();
        if evs.is_empty() {
            continue;
        }
        evs.sort_by_key(|e| (!(e.all_day || e.start_ms < midnight(d)), e.start_ms));
        // the page title already names the chosen day
        if k > 0 {
            agenda.push(Item { header: true, day: day_name(d).into(), ..Default::default() });
        }
        agenda.extend(evs.into_iter().map(|e| item(e, d, now)));
    }
    // a day's events are one group: mark where it starts and ends
    for i in 0..agenda.len() {
        if agenda[i].header {
            continue;
        }
        agenda[i].first = i == 0 || agenda[i - 1].header;
        agenda[i].last = i + 1 == agenda.len() || agenda[i + 1].header;
    }
    agenda
}

pub fn render(ui: &CalendarWindow) {
    let c = ui.global::<Cal>();
    let now = now_ms();
    ST.with(|st| {
        let st = st.borrow();
        let t = today();
        show_month(&c, &st, t);
        show_day_header(&c, &st, t);
        c.set_agenda(ModelRc::new(VecModel::from(agenda_items(&st, now))));
        c.set_next(next_text(&st.events, now).into());
        c.set_has_accounts(st.has_accounts);
        c.set_status(st.status.clone().into());
    });
}

/// Selects `d` and redraws.
pub fn select(ui: &CalendarWindow, d: NaiveDate) {
    crate::state::choose(d);
    render(ui);
}
