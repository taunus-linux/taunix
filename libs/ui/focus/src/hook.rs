//! Where keys and pointer presses meet the engine: before Slint sees a key (`pre_key`), after it handled
//! one (the window event hook), and the watchdog that keeps the focus valid.
use crate::keys::{classify, Class};
use crate::state::{self, Win, ST};
use crate::{nav, tree, Dir, KeyKind, Verdict};
use i_slint_core::items::{AccessibleRole, TextInput};
use i_slint_core::platform::{WindowAdapter, WindowEvent, WindowEventDispatchResult};
use i_slint_core::window::WindowInner;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// After a push or pop animation (`Motion.page` + a little).
const LATE: Duration = Duration::from_millis(420);
const WATCHDOG: Duration = Duration::from_millis(200);

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Install the post-dispatch hook once per thread (after the Slint platform exists). Keeps a previous hook.
pub fn install_hook() {
    if INSTALLED.with(|i| i.get()) {
        return;
    }
    let Ok(prev) = i_slint_core::context::set_window_event_hook(None) else { return };
    let hook =
        move |a: &Rc<dyn WindowAdapter>, ev: &WindowEvent, res: WindowEventDispatchResult| {
            if let Some(p) = &prev {
                p(a, ev, res.clone());
            }
            after(a.window(), ev, res);
        };
    if i_slint_core::context::set_window_event_hook(Some(Box::new(hook))).is_ok() {
        INSTALLED.with(|i| i.set(true));
    }
}

/// Register a window. `keys_first`: start with focus shown (TV). `on_visible` shows or hides focus in the
/// window; `back` runs when nothing in the window handled Back.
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
        last_rect: None,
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

pub fn set_back(w: &slint::Window, back: impl Fn() + 'static) {
    state::with(w, |s| s.back = Rc::new(back));
}

fn registered(w: &slint::Window) -> bool {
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
        if WindowInner::from_pub(w).active()
            && nav::focused(w).is_none_or(|f| !tree::reachable(w, &f))
        {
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

/// A touch or mouse press at `pos`: focus hides; the stop there becomes the anchor for the next key.
pub fn pointer(w: &slint::Window, pos: slint::LogicalPosition) {
    state::set_keys(false);
    if !registered(w) {
        return;
    }
    let scan = tree::Scan::of(w);
    let hit = scan.stops.iter().rev().find(|s| s.rect.contains(pos.x, pos.y));
    // a wheel drags vertically: the page's Flickable must not take the gesture, and it decides before the wheel
    // even sees the press
    let wheel = hit.is_some_and(|s| s.item.accessible_role() == AccessibleRole::Spinbox);
    let hold = state::with(w, |s| {
        s.anchor = hit.map(|s| s.item.downgrade()).unwrap_or_default();
        s.hold.clone()
    });
    if let Some(hold) = hold.flatten() {
        hold(wheel);
    }
}

/// The finger or button is up: scrollers are free again.
pub fn release(w: &slint::Window) {
    if let Some(hold) = state::with(w, |s| s.hold.clone()).flatten() {
        hold(false);
    }
}

/// How the window's Focus.hold is set.
pub fn set_hold(w: &slint::Window, f: impl Fn(bool) + 'static) {
    state::with(w, |s| s.hold = Some(Rc::new(f)));
}

/// A key from Rust-drawn surfaces (Recents, the TV keyboard): focus shows everywhere.
pub fn note_key() {
    state::set_keys(true);
}

fn text_state(item: &i_slint_core::item_tree::ItemRc) -> Option<(usize, i32, i32, bool)> {
    let t = item.downcast::<TextInput>()?;
    let t = t.as_pin_ref();
    let f = || TextInput::FIELD_OFFSETS;
    Some((
        f().text().apply_pin(t).get().len(),
        f().cursor_position_byte_offset().apply_pin(t).get(),
        f().anchor_position_byte_offset().apply_pin(t).get(),
        f().single_line().apply_pin(t).get(),
    ))
}

/// Before Slint sees a key. Swallow: do not dispatch it.
pub fn pre_key(w: &slint::Window, text: &str, kind: KeyKind) -> Verdict {
    let c = classify(text);
    if c == Class::Modifier || kind == KeyKind::Release || !registered(w) {
        return Verdict::Pass;
    }
    let repeat = kind == KeyKind::Repeat;
    if !state::keys() {
        state::set_keys(true);
        if matches!(c, Class::Dir(_) | Class::Ok | Class::Tab { .. }) {
            let anchor =
                state::with(w, |s| std::mem::take(&mut s.anchor)).and_then(|a| a.upgrade());
            match anchor.filter(|a| tree::reachable(w, a)) {
                Some(a) if nav::focused(w).as_ref() != Some(&a) => nav::focus(w, &a, true),
                _ => nav::settle(w),
            }
            let editing = nav::focused(w).is_some_and(|f| tree::text_input(&f));
            return if editing && matches!(c, Class::Dir(_)) {
                Verdict::Pass
            } else {
                Verdict::Swallow
            };
        }
    }
    if !repeat {
        nav::settle(w);
    }
    if repeat && matches!(c, Class::Ok | Class::Back) {
        return Verdict::Swallow;
    }
    let f = nav::focused(w);
    if let (Some(f), Class::Dir(d)) = (&f, c) {
        if let Some((len, cur, anchor, single)) = text_state(f).filter(|_| tree::text_input(f)) {
            let leave = match d {
                Dir::Up | Dir::Down => single,
                Dir::Left => cur == 0 && anchor == 0,
                Dir::Right => cur as usize >= len && anchor == cur,
            };
            if leave {
                nav::step(w, d, repeat);
                return Verdict::Swallow;
            }
        }
    }
    match c {
        Class::Printable => {
            // a selected TextField: start editing, the character lands in it
            if let Some(f) = f.filter(|f| !tree::text_input(f)) {
                if let Some(input) = find_input(&f) {
                    WindowInner::from_pub(w).set_focus_item(
                        &input,
                        true,
                        i_slint_core::items::FocusReason::Programmatic,
                    );
                    if let Some(t) = input.downcast::<TextInput>() {
                        t.as_pin_ref().set_selection_offsets(
                            &WindowInner::from_pub(w).window_adapter(),
                            &input,
                            i32::MAX,
                            i32::MAX,
                        );
                    }
                }
            }
            Verdict::Pass
        }
        Class::Back if crate::back::press(w) => Verdict::Swallow,
        Class::Tab { back } => {
            nav::tab(w, back);
            Verdict::Swallow
        }
        Class::Page { up } => {
            nav::page(w, up);
            Verdict::Swallow
        }
        _ => Verdict::Pass,
    }
}

fn find_input(i: &i_slint_core::item_tree::ItemRc) -> Option<i_slint_core::item_tree::ItemRc> {
    tree::children(i).find_map(|c| {
        if tree::text_input(&c) && tree::reachable_cheap(&c) {
            Some(c)
        } else {
            find_input(&c)
        }
    })
}

/// After Slint dispatched an event.
fn after(w: &slint::Window, ev: &WindowEvent, res: WindowEventDispatchResult) {
    if !registered(w) {
        return;
    }
    let (text, repeat) = match ev {
        WindowEvent::KeyPressed { text } => (text, false),
        WindowEvent::KeyPressRepeated { text } => (text, true),
        WindowEvent::PointerPressed { position, .. } => return pointer(w, *position),
        WindowEvent::WindowActiveChanged(true) if state::keys() => return settle_soon(w),
        _ => return,
    };
    if res == WindowEventDispatchResult::Accepted {
        return settle_soon(w);
    }
    if let Class::Dir(d) = classify(text) {
        nav::step(w, d, repeat);
    }
}

/// Press and release `text` as a keyboard would (tests, forwarding).
pub fn send_key(w: &slint::Window, text: &str) {
    let text: slint::SharedString = text.into();
    if pre_key(w, &text, KeyKind::Press) == Verdict::Pass {
        w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    }
    if pre_key(w, &text, KeyKind::Release) == Verdict::Pass {
        w.dispatch_event(WindowEvent::KeyReleased { text });
    }
}
