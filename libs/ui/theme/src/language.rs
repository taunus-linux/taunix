//! The system's language in a Slint program (`@tr`), also when it changes while the program runs.
use std::cell::RefCell;
use std::time::Duration;

thread_local! {
    static SELECTED: RefCell<String> = const { RefCell::new(String::new()) };
}

fn select() {
    let code = taunus_i18n::current();
    SELECTED.with(|s| {
        if *s.borrow() == code {
            return;
        }
        // a language this program does not have: English
        let ok = slint::select_bundled_translation(&code).is_ok()
            || slint::select_bundled_translation(taunus_i18n::DEFAULT).is_ok();
        if ok {
            *s.borrow_mut() = code;
        }
    });
}

/// Call once per program, on the UI thread, after creating the first window (without it `@tr` shows
/// the keys).
pub fn follow_language() {
    select();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), select);
    // lives as long as the program
    Box::leak(Box::new(timer));
}
