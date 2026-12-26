//! Keeping the app's state over being ended (the shell ends apps in the background, and all of them
//! when the voice assistant opens: SIGTERM, then SIGKILL 500 ms later). `main!` wires
//! [`App::save_state`](crate::App::save_state) and
//! [`App::restore_state`](crate::App::restore_state) to this: saved on SIGTERM, and every few
//! seconds when it changed (so a kill loses little); given back when the app is started again from
//! Recents.
use std::cell::RefCell;
use std::time::Duration;
use taunus_core::lifecycle;

/// How often the state is looked at (and saved when it changed).
const EVERY: Duration = Duration::from_secs(2);

struct Keeper {
    app_id: &'static str,
    get: Box<dyn Fn() -> Option<serde_json::Value>>,
    last: Option<serde_json::Value>,
    _timer: slint::Timer,
}

thread_local! {
    static KEEPER: RefCell<Option<Keeper>> = const { RefCell::new(None) };
}

#[doc(hidden)]
pub fn __keep(app_id: &'static str, get: impl Fn() -> Option<serde_json::Value> + 'static) {
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, EVERY, save_now);
    KEEPER.with(|k| {
        *k.borrow_mut() = Some(Keeper { app_id, get: Box::new(get), last: None, _timer: timer })
    });
}

/// Saves the state now if it changed (the framework does this by itself; for an app that wants it
/// at once, e.g. after a big change).
pub fn save_now() {
    KEEPER.with(|k| {
        let mut k = k.borrow_mut();
        let Some(k) = k.as_mut() else { return };
        if let Some(v) = (k.get)() {
            if k.last.as_ref() != Some(&v) {
                lifecycle::save_state(k.app_id, &v);
                k.last = Some(v);
            }
        }
    });
}

/// SIGTERM: save, then exit (main! installs it first thing, before any thread).
#[doc(hidden)]
pub fn __on_terminate() {
    lifecycle::on_terminate(|| {
        let queued = slint::invoke_from_event_loop(|| {
            save_now();
            lifecycle::exit();
        });
        // no event loop to save on: `on_terminate` ends the process after its grace time
        if let Err(e) = queued {
            eprintln!("taunus-app: saving state on SIGTERM: {e}");
        }
    });
}
