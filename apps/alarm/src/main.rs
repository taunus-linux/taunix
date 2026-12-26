//! taunus-alarm (shown as "Alarm"/"Clock"): alarms, timer and stopwatch. A view of taunus-clockd,
//! which keeps them and rings (also when this app has been ended in the background). The app
//! only remembers which page was open.
taunus_i18n::load!();
use slint::ComponentHandle;
use std::time::Duration;
use taunus_theme::Look;

mod actions;
mod format;
mod page;
mod service;
mod sounds;
mod view;

slint::include_modules!();

const APP_ID: &str = "org.taunus.Alarm";

/// Keeps the screen moving: fast while the stopwatch runs on screen, else once a second; the page
/// is saved when it changes. Stops when the returned timer is dropped.
fn start_ticker(ui: &AlarmWindow) -> slint::Timer {
    let weak = ui.as_weak();
    let ticker = slint::Timer::default();
    let last_page = std::cell::Cell::new(ui.global::<Clock>().get_page());
    let n = std::cell::Cell::new(0u32);
    ticker.start(slint::TimerMode::Repeated, Duration::from_millis(40), move || {
        let Some(ui) = weak.upgrade() else { return };
        let c = ui.global::<Clock>();
        // hundredths while the stopwatch runs on screen, else about once a second
        n.set((n.get() + 1) % 25);
        if (c.get_page() == 2 && c.get_sw_running()) || n.get() == 0 {
            view::refresh(&ui);
        }
        if c.get_page() != last_page.get() {
            last_page.set(c.get_page());
            page::save();
        }
    });
    ticker
}

/// The wallpaper's colours, worked out off the UI thread.
fn load_look(ui: &AlarmWindow) {
    let weak = ui.as_weak();
    std::thread::spawn(move || match Look::current((1280, 800)) {
        Ok(look) => {
            let _ = weak.upgrade_in_event_loop(move |ui| {
                taunus_theme::apply!(ui.global::<Theme>(), &look);
            });
        }
        Err(e) => eprintln!("taunus-alarm: loading the look: {e}"),
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ui = AlarmWindow::new()?;
    taunus_theme::follow_language();
    slint::set_xdg_app_id(APP_ID)?;
    taunus_theme::attach!(ui);
    page::restore(&ui);
    actions::connect(&ui);
    sounds::connect(&ui);
    service::listen(ui.as_weak());
    let _ticker = start_ticker(&ui);
    load_look(&ui);
    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-alarm");
    ui.run()?;
    Ok(())
}
