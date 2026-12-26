//! taunus-alarm (shown as "Alarm"/"Clock"): alarms, timer and stopwatch. A view of taunus-clockd,
//! which keeps them and rings (also when this app has been ended in the background). The app
//! only remembers which page was open.
taunus_i18n::load!();
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use taunus_clockd::{now_ms, Alarm, Clock as Model_};
use taunus_i18n::t;
use taunus_theme::Look;

mod sounds;

slint::include_modules!();

const APP_ID: &str = "org.taunus.Alarm";
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

thread_local! {
    static CLOCK: RefCell<Model_> = RefCell::new(Model_::default());
    static CONN: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
}

/// Send a request to taunus-clockd.
fn send(v: serde_json::Value) {
    CONN.with(|c| {
        if let Some(s) = c.borrow_mut().as_mut() {
            let _ = s.write_all(format!("{v}\n").as_bytes());
        }
    });
}

/// Connect, starting the service if it is not running (normally the session starts it).
fn connect() -> Option<UnixStream> {
    let path = taunus_clockd::socket();
    if let Ok(s) = UnixStream::connect(&path) {
        return Some(s);
    }
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new("taunus-clockd");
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
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(s) = UnixStream::connect(&path) {
            return Some(s);
        }
    }
    None
}

fn hhmm(h: u32, m: u32) -> String {
    format!("{h:02}:{m:02}")
}

/// 1:02:03 / 02:03
fn hms(ms: i64) -> String {
    let s = (ms + 999) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// 02:03.45 (hours in front when needed)
fn stopwatch_text(ms: i64) -> String {
    let cs = ms / 10;
    let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{c:02}")
    } else {
        format!("{m:02}:{s:02}.{c:02}")
    }
}

fn next_text(c: &Model_, now: i64) -> String {
    match c.next_alarm(now) {
        Some(t) => {
            let (h, m, wd) = taunus_clockd::hm(t);
            let day = if t - now < 24 * 3600_000 && wd == taunus_clockd::weekday(now) {
                String::new()
            } else {
                format!("{} ", DAYS[wd])
            };
            t!("alarm.next", day, hhmm(h, m), taunus_clockd::until_text(t - now))
        }
        None => t!("alarm.no-alarm"),
    }
}

/// Everything time-dependent on screen (called on updates and by the ticker).
fn refresh(ui: &AlarmWindow) {
    let c = ui.global::<Clock>();
    let now = now_ms();
    CLOCK.with(|m| {
        let m = m.borrow();
        c.set_next(next_text(&m, now).into());
        match &m.timer {
            Some(t) => {
                let left = t.left(now);
                c.set_timer_state(if t.end_ms.is_some() { "running" } else { "paused" }.into());
                c.set_timer_left(hms(left).into());
                c.set_timer_progress(if t.total_ms > 0 {
                    1.0 - left as f32 / t.total_ms as f32
                } else {
                    0.0
                });
                c.set_timer_ends(
                    match t.end_ms {
                        Some(e) => {
                            let (h, mi, _) = taunus_clockd::hm(e);
                            t!("alarm.rings-at", hhmm(h, mi))
                        }
                        None => t!("alarm.paused"),
                    }
                    .into(),
                );
                c.set_timer_summary(
                    if t.end_ms.is_none() {
                        t!("alarm.paused-summary", hms(left))
                    } else {
                        hms(left)
                    }
                    .into(),
                );
            }
            None => {
                c.set_timer_state("idle".into());
                c.set_timer_summary("".into());
            }
        }
        let sw = &m.stopwatch;
        let e = sw.elapsed(now);
        c.set_sw_running(sw.since_ms.is_some());
        c.set_sw_zero(e == 0 && sw.since_ms.is_none());
        c.set_sw_text(stopwatch_text(e).into());
        c.set_sw_summary(if e == 0 && sw.since_ms.is_none() { "".into() } else { hms(e).into() });
    });
}

/// A new state from the service.
fn update(ui: &AlarmWindow, m: Model_) {
    let c = ui.global::<Clock>();
    let items: Vec<AlarmItem> = m
        .alarms
        .iter()
        .map(|a| {
            let mut detail = a.days_text();
            if !a.label.is_empty() {
                detail = format!("{} · {detail}", a.label);
            }
            AlarmItem {
                id: a.id as i32,
                time: hhmm(a.hour, a.minute).into(),
                detail: detail.into(),
                on: a.on,
            }
        })
        .collect();
    c.set_alarms(ModelRc::new(VecModel::from(items)));
    let laps = &m.stopwatch.laps;
    let rows: Vec<Lap> = (0..laps.len())
        .rev()
        .map(|i| Lap {
            name: t!("alarm.lap", i + 1).into(),
            lap: stopwatch_text(laps[i] - if i > 0 { laps[i - 1] } else { 0 }).into(),
            total: stopwatch_text(laps[i]).into(),
        })
        .collect();
    c.set_laps(ModelRc::new(VecModel::from(rows)));
    c.set_timer_ringtone(m.timer_ringtone.as_str().into());
    CLOCK.with(|x| *x.borrow_mut() = m);
    refresh(ui);
}

fn days_model(days: [bool; 7]) -> ModelRc<bool> {
    ModelRc::new(VecModel::from(days.to_vec()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ui = AlarmWindow::new()?;
    taunus_theme::follow_language();
    slint::set_xdg_app_id(APP_ID)?;
    taunus_theme::attach!(ui);
    let c = ui.global::<Clock>();
    // back on the page it was on (also after being ended in the background)
    let saved = taunus_core::lifecycle::load_state("alarm");
    c.set_page(saved.as_ref().and_then(|v| v["page"].as_i64()).unwrap_or(0) as i32);
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| {
            SAVE_PAGE.with(|f| f.borrow().as_ref().map(|f| f()));
            taunus_core::lifecycle::exit();
        });
    });
    let weak = ui.as_weak();
    SAVE_PAGE.with(|f| {
        *f.borrow_mut() = Some(Box::new(move || {
            if let Some(ui) = weak.upgrade() {
                taunus_core::lifecycle::save_state(
                    "alarm",
                    &serde_json::json!({ "page": ui.global::<Clock>().get_page() }),
                );
            }
        }))
    });

    // ---- callbacks
    c.on_toggle(|id, on| {
        let a = CLOCK.with(|m| m.borrow().alarms.iter().find(|a| a.id == id as u64).cloned());
        if let Some(mut a) = a {
            a.on = on;
            send(serde_json::json!({ "alarm": a }));
        }
    });
    let weak = ui.as_weak();
    c.on_edit(move |id| {
        let ui = weak.unwrap();
        let c = ui.global::<Clock>();
        let a = CLOCK.with(|m| m.borrow().alarms.iter().find(|a| a.id == id as u64).cloned());
        let a = a.unwrap_or(Alarm { hour: 7, minute: 0, ..Default::default() });
        c.set_edit_hour(a.hour as i32);
        c.set_edit_minute(a.minute as i32);
        c.set_edit_days(days_model(a.days));
        c.set_edit_label(a.label.into());
        c.set_edit_ringtone(a.ringtone.into());
        c.set_picking(false);
        c.set_edit_id(if id > 0 { a.id as i32 } else { 0 });
    });
    let weak = ui.as_weak();
    c.on_toggle_day(move |i| {
        let ui = weak.unwrap();
        let days = ui.global::<Clock>().get_edit_days();
        if let Some(v) = days.row_data(i as usize) {
            days.set_row_data(i as usize, !v);
        }
    });
    let weak = ui.as_weak();
    c.on_save(move || {
        let ui = weak.unwrap();
        let c = ui.global::<Clock>();
        let mut days = [false; 7];
        for (i, d) in c.get_edit_days().iter().enumerate().take(7) {
            days[i] = d;
        }
        let a = Alarm {
            id: c.get_edit_id().max(0) as u64,
            hour: c.get_edit_hour() as u32,
            minute: c.get_edit_minute() as u32,
            days,
            label: c.get_edit_label().trim().to_string(),
            ringtone: c.get_edit_ringtone().into(),
            on: true,
        };
        send(serde_json::json!({ "alarm": a }));
        c.set_edit_id(-1);
    });
    let weak = ui.as_weak();
    c.on_delete(move || {
        let ui = weak.unwrap();
        let c = ui.global::<Clock>();
        send(serde_json::json!({ "delete": c.get_edit_id() }));
        c.set_edit_id(-1);
    });
    c.on_timer(|what: SharedString, ms| {
        send(serde_json::json!({ "timer": what.as_str(), "ms": ms }))
    });
    c.on_stopwatch(|what: SharedString| send(serde_json::json!({ "stopwatch": what.as_str() })));
    c.on_set_timer_ringtone(|id: SharedString| {
        send(serde_json::json!({ "timer_ringtone": id.as_str() }))
    });
    sounds::connect(&ui);

    // ---- the service: state pushed on every change
    let weak = ui.as_weak();
    std::thread::spawn(move || loop {
        if let Some(s) = connect() {
            if let Ok(w) = s.try_clone() {
                let _ =
                    weak.upgrade_in_event_loop(move |_| CONN.with(|c| *c.borrow_mut() = Some(w)));
            }
            for line in BufReader::new(s).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                let Ok(m) = serde_json::from_value::<Model_>(v["clock"].clone()) else { continue };
                let _ = weak.upgrade_in_event_loop(move |ui| update(&ui, m));
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    });

    // ---- ticking: fast while the stopwatch runs on screen, else once a second; the page is saved too
    let weak = ui.as_weak();
    let ticker = slint::Timer::default();
    let last_page = std::cell::Cell::new(c.get_page());
    let n = std::cell::Cell::new(0u32);
    ticker.start(slint::TimerMode::Repeated, Duration::from_millis(40), move || {
        let Some(ui) = weak.upgrade() else { return };
        let c = ui.global::<Clock>();
        // hundredths while the stopwatch runs on screen, else about once a second
        n.set((n.get() + 1) % 25);
        if (c.get_page() == 2 && c.get_sw_running()) || n.get() == 0 {
            refresh(&ui);
        }
        if c.get_page() != last_page.get() {
            last_page.set(c.get_page());
            SAVE_PAGE.with(|f| f.borrow().as_ref().map(|f| f()));
        }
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
    taunus_devtools::serve("taunus-alarm");
    ui.run()?;
    Ok(())
}

thread_local! {
    static SAVE_PAGE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}
