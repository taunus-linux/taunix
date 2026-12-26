//! Taunus Calendar: a month with the busy days marked, and the agenda from the chosen day on.
//! Events come from taunus-accountsd (which syncs the accounts set up in Settings › Accounts);
//! this app only shows them.
taunus_i18n::load!();
use chrono::{Datelike, Duration as Days, Local, NaiveDate, TimeZone};
use serde::Deserialize;
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use taunus_i18n::{t, tn};
use taunus_theme::Look;

slint::include_modules!();

const APP_ID: &str = "org.taunus.Calendar";
const AGENDA_DAYS: i64 = 28;

#[derive(Deserialize, Clone, Debug, Default)]
struct Ev {
    title: String,
    #[serde(default)]
    location: String,
    start_ms: i64,
    end_ms: i64,
    #[serde(default)]
    all_day: bool,
    #[serde(default)]
    color: String,
    #[serde(default)]
    cal_name: String,
}

struct State {
    selected: NaiveDate,
    month: NaiveDate, // first of the shown month
    events: Vec<Ev>,
    has_accounts: bool,
    status: String,
}

thread_local! {
    static CONN: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
    static ST: RefCell<State> = RefCell::new(State {
        selected: today(),
        month: first(today()),
        events: vec![],
        has_accounts: true,
        status: String::new(),
    });
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

fn first(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap()
}

fn midnight(d: NaiveDate) -> i64 {
    Local
        .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or(0)
}

fn now_ms() -> i64 {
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

fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-accountsd.sock")
}

fn send(v: serde_json::Value) {
    CONN.with(|c| {
        if let Some(s) = c.borrow_mut().as_mut() {
            let _ = s.write_all(format!("{v}\n").as_bytes());
        }
    });
}

fn dial() -> Option<UnixStream> {
    if let Ok(s) = UnixStream::connect(socket()) {
        return Some(s);
    }
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new("taunus-accountsd");
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    if let Ok(mut child) = c.spawn() {
        std::thread::spawn(move || child.wait());
    }
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(s) = UnixStream::connect(socket()) {
            return Some(s);
        }
    }
    None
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

fn on_day(e: &Ev, d: NaiveDate) -> bool {
    let (a, b) = (midnight(d), midnight(d + Days::days(1)));
    e.start_ms < b && e.end_ms > a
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

fn render(ui: &CalendarWindow) {
    let c = ui.global::<Cal>();
    let now = now_ms();
    ST.with(|st| {
        let st = st.borrow();
        let t = today();
        c.set_month_title(st.month.format("%B %Y").to_string().into());
        let start = st.month - Days::days(st.month.weekday().num_days_from_monday() as i64);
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
        c.set_agenda(ModelRc::new(VecModel::from(agenda)));
        c.set_next(next_text(&st.events, now).into());
        c.set_has_accounts(st.has_accounts);
        c.set_status(st.status.clone().into());
    });
}

fn ago(ms: i64) -> String {
    let m = (now_ms() - ms) / 60_000;
    match m {
        _ if ms <= 0 => String::new(),
        0 => t!("calendar.synced-now"),
        1..=59 => t!("calendar.synced-min", m),
        _ => t!("calendar.synced-hours", m / 60),
    }
}

fn message(ui: &CalendarWindow, v: serde_json::Value) {
    if let Some(acc) = v["accounts"].as_array() {
        let cal: Vec<&serde_json::Value> = acc
            .iter()
            .filter(|a| a["services"].as_array().is_some_and(|s| s.iter().any(|x| x == "calendar")))
            .collect();
        let problem = cal.iter().find_map(|a| {
            a["status"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| format!("{}: {s}", a["name"].as_str().unwrap_or("")))
        });
        let synced = cal.iter().filter_map(|a| a["synced_ms"].as_i64()).max().unwrap_or(0);
        ST.with(|st| {
            let mut st = st.borrow_mut();
            st.has_accounts = !cal.is_empty();
            st.status = if v["syncing"] == true {
                t!("calendar.syncing")
            } else {
                problem.unwrap_or_else(|| ago(synced))
            };
        });
        render(ui);
    } else if v.get("events_changed").is_some() {
        send(serde_json::json!({"events": {"from": 0, "to": i64::MAX}, "rid": 1}));
    } else if let Some(evs) = v.get("events") {
        let events: Vec<Ev> = serde_json::from_value(evs.clone()).unwrap_or_default();
        ST.with(|st| st.borrow_mut().events = events);
        render(ui);
    }
}

fn select(ui: &CalendarWindow, d: NaiveDate) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.selected = d;
        st.month = first(d);
    });
    render(ui);
}

fn save() {
    let d = ST.with(|st| st.borrow().selected);
    taunus_core::lifecycle::save_state(
        "calendar",
        &serde_json::json!({ "selected": d.to_string() }),
    );
}

#[cfg(feature = "shot")]
fn shot(events: &str, out: &str) -> Result<(), Box<dyn std::error::Error>> {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use std::rc::Rc;
    struct P(Rc<MinimalSoftwareWindow>);
    impl slint::platform::Platform for P {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }
    let (w, h) = (1280u32, 800u32);
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(win.clone()))).map_err(|e| format!("{e:?}"))?;
    win.set_size(slint::PhysicalSize::new(w, h));
    let ui = CalendarWindow::new()?;
    taunus_theme::follow_language();
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(events)?)?;
    message(&ui, serde_json::json!({"accounts": v["accounts"], "syncing": false}));
    message(&ui, serde_json::json!({"events": v["events"]}));
    ui.show()?;
    for _ in 0..6 {
        slint::platform::update_timers_and_animations();
    }
    win.request_redraw();
    let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
    win.draw_if_needed(|r| {
        r.render(&mut buf, w as usize);
    });
    let rgb: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    taunus_wallpaper::write_png(
        &taunus_wallpaper::Image { w: w as usize, h: h as usize, rgb },
        std::path::Path::new(out),
    )?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "shot")]
    {
        let a: Vec<String> = std::env::args().collect();
        if a.get(1).map(|s| s.as_str()) == Some("--shot") {
            return shot(&a[2], &a[3]);
        }
    }
    let ui = CalendarWindow::new()?;
    taunus_theme::follow_language();
    slint::set_xdg_app_id(APP_ID)?;
    taunus_theme::attach!(ui);
    // back on the day it showed (also after being ended in the background)
    if let Some(d) = taunus_core::lifecycle::load_state("calendar")
        .and_then(|v| v["selected"].as_str().and_then(|s| s.parse::<NaiveDate>().ok()))
    {
        ST.with(|st| {
            let mut st = st.borrow_mut();
            st.selected = d;
            st.month = first(d);
        });
    }
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| {
            save();
            taunus_core::lifecycle::exit();
        });
    });
    render(&ui);

    let c = ui.global::<Cal>();
    let weak = ui.as_weak();
    c.on_prev_month(move || {
        let Some(ui) = weak.upgrade() else { return };
        ST.with(|st| {
            let mut st = st.borrow_mut();
            st.month = first(st.month - Days::days(1));
        });
        render(&ui);
    });
    let weak = ui.as_weak();
    c.on_next_month(move || {
        let Some(ui) = weak.upgrade() else { return };
        ST.with(|st| {
            let mut st = st.borrow_mut();
            st.month = first(st.month + Days::days(31));
        });
        render(&ui);
    });
    let weak = ui.as_weak();
    c.on_select(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let m = ST.with(|st| st.borrow().month);
        let start = m - Days::days(m.weekday().num_days_from_monday() as i64);
        select(&ui, start + Days::days(i as i64));
        save();
    });
    let weak = ui.as_weak();
    c.on_today(move || {
        if let Some(ui) = weak.upgrade() {
            select(&ui, today());
            save();
        }
    });
    c.on_add_account(|| {
        let _ = std::process::Command::new("taunus-settings")
            .arg("accounts")
            .stdin(std::process::Stdio::null())
            .spawn()
            .map(|mut ch| std::thread::spawn(move || ch.wait()));
    });
    c.on_sync(|| send(serde_json::json!({"sync": true})));

    // ---- the service
    let weak = ui.as_weak();
    std::thread::spawn(move || loop {
        if let Some(s) = dial() {
            if let Ok(w) = s.try_clone() {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    CONN.with(|c| *c.borrow_mut() = Some(w));
                    ui.global::<Cal>().set_online(true);
                    send(serde_json::json!({"events": {"from": 0, "to": i64::MAX}, "rid": 1}));
                });
            }
            for line in BufReader::new(s).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                let _ = weak.upgrade_in_event_loop(move |ui| message(&ui, v));
            }
        }
        let _ = weak.upgrade_in_event_loop(|ui| {
            CONN.with(|c| *c.borrow_mut() = None);
            ui.global::<Cal>().set_online(false);
        });
        std::thread::sleep(Duration::from_secs(2));
    });

    // "now" markers, past events and the date move on
    let weak = ui.as_weak();
    let ticker = slint::Timer::default();
    let day = std::cell::Cell::new(today());
    ticker.start(slint::TimerMode::Repeated, Duration::from_secs(30), move || {
        let Some(ui) = weak.upgrade() else { return };
        if day.get() != today() {
            // midnight: follow along if today was shown
            if ST.with(|st| st.borrow().selected) == day.get() {
                select(&ui, today());
            }
            day.set(today());
        }
        render(&ui);
    });

    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let look = Look::current((1280, 800)).ok();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Some(look) = look {
                taunus_theme::apply!(ui.global::<Theme>(), &look);
            }
        });
    });
    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-calendar");
    ui.run()?;
    Ok(())
}
