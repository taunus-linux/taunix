//! A window's registration with the engine, and its timers: settling and the focus watchdog.
use crate::state::{self, Win, ST};
use crate::{nav, tree, Dir};
use i_slint_core::window::WindowInner;
use std::rc::Rc;
use std::time::Duration;

/// After a push or pop animation (`Motion.page` + a little).
const LATE: Duration = Duration::from_millis(420);
const WATCHDOG: Duration = Duration::from_millis(200);
/// The watchdog acts on the third tick in a row (400 ms or more): during a page slide the old
/// focus is out of reach before the new page can be reached.
const LOST_TICKS: u8 = 3;

/// Register a window. `keys_first`: start with focus shown (TV). `on_visible` shows or hides focus
/// in the window; `back` runs when nothing in the window handled Back.
pub fn register(
    w: &slint::Window,
    keys_first: bool,
    on_visible: impl Fn(bool) + 'static,
    back: impl Fn() + 'static,
) {
    let key = state::key(w);
    let adapter = Rc::downgrade(&WindowInner::from_pub(w).window_adapter());
    let win = Win {
        key,
        adapter,
        on_visible: Rc::new(on_visible),
        back: Rc::new(back),
        hold: None,
        history: Default::default(),
        last: Default::default(),
        last_place: None,
        lost: 0,
        last_trap: Default::default(),
        anchor: Default::default(),
        soon: Default::default(),
        late: Default::default(),
        watchdog: Default::default(),
        enter: Default::default(),
    };
    win.watchdog.start(slint::TimerMode::Repeated, WATCHDOG, move || watchdog(key));
    let vis = win.on_visible.clone();
    ST.with(|s| {
        let mut s = s.borrow_mut();
        s.wins.retain(|x| x.key != key && x.adapter.strong_count() > 0);
        s.wins.push(win);
    });
    if keys_first {
        state::set_keys(true);
    }
    vis(state::keys());
    if state::keys() {
        settle_soon(w);
    }
}

/// Replace what runs when nothing in the window handled Back.
pub fn set_back(w: &slint::Window, back: impl Fn() + 'static) {
    state::with(w, |s| s.back = Rc::new(back));
}

pub(crate) fn registered(w: &slint::Window) -> bool {
    state::with(w, |_| ()).is_some()
}

fn with_window(key: usize, f: impl FnOnce(&slint::Window)) {
    if let Some(a) = state::window(key) {
        f(a.window());
    }
}

fn watchdog(key: usize) {
    if !state::keys() {
        return;
    }
    with_window(key, |w| {
        let out = WindowInner::from_pub(w).active()
            && nav::focused(w).is_none_or(|f| !tree::reachable(w, &f));
        let due = state::with(w, |s| {
            s.lost = if out { s.lost.saturating_add(1) } else { 0 };
            s.lost >= LOST_TICKS
        });
        if due == Some(true) {
            nav::settle(w);
        }
    });
}

/// Settle on the next turn of the event loop and again after page animations.
pub fn settle_soon(w: &slint::Window) {
    let key = state::key(w);
    state::with(w, |s| {
        s.soon.start(slint::TimerMode::SingleShot, Duration::ZERO, move || {
            with_window(key, nav::settle)
        });
        s.late.start(slint::TimerMode::SingleShot, LATE, move || with_window(key, nav::settle));
    });
}

/// Step towards `d` once the layout is done (a page that just opened); again after its animation if
/// there was nothing yet. Pointer modality: nothing.
pub fn enter(w: &slint::Window, d: Dir) {
    if !state::keys() {
        return;
    }
    let key = state::key(w);
    state::with(w, |s| {
        s.enter.start(slint::TimerMode::SingleShot, Duration::ZERO, move || {
            with_window(key, |w| {
                if !nav::step(w, d, true) {
                    state::with(w, |s| {
                        s.enter.start(slint::TimerMode::SingleShot, LATE, move || {
                            with_window(key, |w| {
                                nav::step(w, d, false);
                            })
                        })
                    });
                }
            })
        })
    });
}
