//! About › software update: asks taunus-updated (root, /run/taunus-updated.sock) and shows what it
//! answers. A tap checks; when a version is offered, the same row installs it (the device
//! restarts).
use crate::{worker, Backend, SettingsWindow};
use slint::ComponentHandle;
use std::cell::Cell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use taunus_i18n::t;
use taunus_system::update::{Phase, Status, SOCKET};

/// One request line, one status line; None when the service is not running.
fn ask(cmd: &str) -> Option<Status> {
    let mut s = UnixStream::connect(SOCKET).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
    writeln!(s, "{cmd}").ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn megabytes(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / (1u64 << 30) as f64)
    } else {
        format!("{} MB", b >> 20)
    }
}

/// (title, value, footer, busy, tappable) of the row for a status.
fn texts(st: Option<&Status>) -> (String, String, String, bool, bool) {
    let none = String::new;
    let Some(st) = st else {
        return (t!("about.update-check"), t!("about.update-unavailable"), none(), false, false);
    };
    match st.phase {
        Phase::Idle => (t!("about.update-check"), none(), none(), false, true),
        Phase::Checking => {
            (t!("about.update-check"), t!("about.update-checking"), none(), true, false)
        }
        Phase::UpToDate => {
            (t!("about.update-check"), t!("about.update-uptodate"), none(), false, true)
        }
        Phase::Available => (
            t!("about.update-install", st.version),
            megabytes(st.size),
            t!("about.update-footer"),
            false,
            true,
        ),
        Phase::Downloading => (
            t!("about.update-install", st.version),
            t!("about.update-downloading", st.percent),
            t!("about.update-footer"),
            true,
            false,
        ),
        Phase::Verifying => (
            t!("about.update-install", st.version),
            t!("about.update-verifying"),
            t!("about.update-footer"),
            true,
            false,
        ),
        Phase::Installing => (
            t!("about.update-install", st.version),
            t!("about.update-installing"),
            none(),
            true,
            false,
        ),
        Phase::Error => {
            (t!("about.update-check"), none(), t!("about.update-error", st.error), false, true)
        }
    }
}

thread_local! {
    /// true while the service is busy: the page then looks again every second
    static POLLING: Cell<bool> = const { Cell::new(false) };
}

fn show(ui: &SettingsWindow, st: Option<&Status>) {
    let (title, value, footer, busy, tappable) = texts(st);
    let b = ui.global::<Backend>();
    b.set_update_title(title.into());
    b.set_update_value(value.into());
    b.set_update_footer(footer.into());
    b.set_update_busy(busy);
    b.set_update_enabled(tappable);
    b.set_update_offered(st.is_some_and(|s| s.phase == Phase::Available));
    POLLING.with(|p| p.set(busy));
}

/// Asks (`cmd`) on a worker thread and shows the answer on the UI thread.
fn query(ui: &SettingsWindow, cmd: &'static str) {
    let weak = ui.as_weak();
    worker::spawn(move || {
        let st = ask(cmd);
        let _ = weak.upgrade_in_event_loop(move |ui| show(&ui, st.as_ref()));
    });
}

/// Shows the current state when the page opens.
pub fn refresh(ui: &SettingsWindow) {
    query(ui, "status");
}

pub fn connect(ui: &SettingsWindow) {
    refresh(ui);
    // while a check or a download runs, look again every second
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        if let (true, Some(ui)) = (POLLING.with(Cell::get), weak.upgrade()) {
            query(&ui, "status");
        }
    });
    std::mem::forget(timer);
    let weak = ui.as_weak();
    ui.global::<Backend>().on_update_tap(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        let cmd = if b.get_update_offered() { "install" } else { "check" };
        // busy at once: the answer to the request replaces this
        b.set_update_busy(true);
        POLLING.with(|p| p.set(true));
        query(&ui, cmd);
    });
}
