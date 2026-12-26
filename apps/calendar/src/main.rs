//! Taunus Calendar: a month with the busy days marked, and the agenda from the chosen day on.
//! Events come from taunus-accountsd (which syncs the accounts set up in Settings › Accounts);
//! this app only shows them.
taunus_i18n::load!();

mod service;
#[cfg(feature = "shot")]
mod shot;
mod state;
mod view;
mod words;

use chrono::{Duration as Days, NaiveDate};
use slint::ComponentHandle;
use state::{choose, first, grid_start, today, ST};
use std::time::Duration;
use taunus_theme::Look;
use view::{render, select};

slint::include_modules!();

const APP_ID: &str = "org.taunus.Calendar";

fn save() {
    let d = ST.with(|st| st.borrow().selected);
    taunus_core::lifecycle::save_state(
        "calendar",
        &serde_json::json!({ "selected": d.to_string() }),
    );
}

/// Back on the day it showed (also after being ended in the background).
fn restore() {
    if let Some(d) = taunus_core::lifecycle::load_state("calendar")
        .and_then(|v| v["selected"].as_str().and_then(|s| s.parse::<NaiveDate>().ok()))
    {
        choose(d);
    }
}

/// Shows the month of the day that `step` gives from the shown month's first day.
fn turn_month(ui: &CalendarWindow, step: Days) {
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.month = first(st.month + step);
    });
    render(ui);
}

fn bind(ui: &CalendarWindow) {
    let c = ui.global::<Cal>();
    let weak = ui.as_weak();
    c.on_prev_month(move || {
        let Some(ui) = weak.upgrade() else { return };
        turn_month(&ui, Days::days(-1));
    });
    let weak = ui.as_weak();
    c.on_next_month(move || {
        let Some(ui) = weak.upgrade() else { return };
        turn_month(&ui, Days::days(31));
    });
    let weak = ui.as_weak();
    c.on_select(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let start = grid_start(ST.with(|st| st.borrow().month));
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
        // through the shell: Back in Settings, and an added account, return here
        let add = !ST.with(|st| st.borrow().has_accounts);
        let page = if add { "settings accounts add" } else { "settings accounts" };
        if !taunus_core::control::send(page) {
            eprintln!("calendar: the shell did not open Settings");
        }
    });
    let weak = ui.as_weak();
    c.on_open_next(move || {
        let Some(ui) = weak.upgrade() else { return };
        if let Some(d) = view::next_day() {
            select(&ui, d);
            save();
        }
    });
    c.on_sync(|| service::send(serde_json::json!({"sync": true})));
}

/// "now" markers, past events and the date move on. Runs as long as the returned timer lives.
fn start_ticker(ui: &CalendarWindow) -> slint::Timer {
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

    ticker
}

/// The wallpaper's colours, computed off the UI thread.
fn load_look(ui: &CalendarWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let look = Look::current((1280, 800))
            .map_err(|e| eprintln!("calendar: wallpaper colours: {e}"))
            .ok();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Some(look) = look {
                taunus_theme::apply!(ui.global::<Theme>(), &look);
            }
        });
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "shot")]
    {
        let a: Vec<String> = std::env::args().collect();
        if a.get(1).map(|s| s.as_str()) == Some("--shot") {
            let (events, out) = shot::paths(&a[2..])?;
            return shot::run(events, out);
        }
    }
    let ui = CalendarWindow::new()?;
    taunus_theme::follow_language();
    slint::set_xdg_app_id(APP_ID)?;
    taunus_theme::attach!(ui);
    restore();
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| {
            save();
            taunus_core::lifecycle::exit();
        });
    });
    render(&ui);
    bind(&ui);
    service::connect(&ui);
    let _ticker = start_ticker(&ui);
    load_look(&ui);
    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-calendar");
    ui.run()?;
    Ok(())
}
