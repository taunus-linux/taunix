//! The event loop, timers, `later` from other threads, the system language and form factor.
use super::*;

/// The event loop, until the last window closes or `tui_quit`. With TAUNUS_SHOT: the picture, then
/// back.
#[no_mangle]
pub extern "C" fn tui_run() -> i32 {
    let shot = STATE.with(|s| s.borrow_mut().shot.take());
    if let Some(shot) = shot {
        return shot.take().map(|_| 1).unwrap_or_else(fail);
    }
    slint::run_event_loop().map(|_| 1).unwrap_or_else(|e| fail(e.to_string()))
}

/// Makes `tui_run` return.
#[no_mangle]
pub extern "C" fn tui_quit() {
    if let Err(e) = slint::quit_event_loop() {
        eprintln!("taunus-ui: quit: {e}");
    }
}

/// dispatch(user, []) after `ms`, once or every `ms`; an id for `tui_timer_stop`.
#[no_mangle]
pub extern "C" fn tui_timer(ms: u64, repeat: i32, user: u64) -> u64 {
    let t = slint::Timer::default();
    let mode = if repeat != 0 { slint::TimerMode::Repeated } else { slint::TimerMode::SingleShot };
    t.start(mode, std::time::Duration::from_millis(ms), move || {
        call_out(user, &J::Array(vec![]));
    });
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let id = s.next;
        s.next += 1;
        s.timers.insert(id, t);
        id
    })
}

/// Stops and drops a timer; an unknown id is ignored.
#[no_mangle]
pub extern "C" fn tui_timer_stop(id: u64) {
    STATE.with(|s| s.borrow_mut().timers.remove(&id));
}

/// From any thread: dispatch(user, []) on the UI thread, soon.
#[no_mangle]
pub extern "C" fn tui_later(user: u64) -> i32 {
    slint::invoke_from_event_loop(move || {
        call_out(user, &J::Array(vec![]));
    })
    .map(|_| 1)
    .unwrap_or_else(|e| fail(e.to_string()))
}

/// The system's language code ("de"), for the program's own texts.
#[no_mangle]
pub extern "C" fn tui_language() -> *mut c_char {
    CString::new(taunus_i18n::current()).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

/// 1 on a TV (remote) form factor, else 0.
#[no_mangle]
pub extern "C" fn tui_is_tv() -> i32 {
    (taunus_core::form::form_factor() == taunus_core::form::FormFactor::Tv) as i32
}
