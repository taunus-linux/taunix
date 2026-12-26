//! Per-process and per-window navigation state (one UI thread: thread-local).
use crate::place::Place;
use i_slint_core::item_tree::{ItemRc, ItemWeak};
use i_slint_core::window::{WindowAdapter, WindowInner};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

const HISTORY: usize = 16;

pub struct Win {
    pub key: usize,
    pub adapter: Weak<dyn WindowAdapter>,
    pub on_visible: Rc<dyn Fn(bool)>,
    pub back: Rc<dyn Fn()>,
    // sets Focus.hold (a press on a wheel)
    pub hold: Option<Rc<dyn Fn(bool)>>,
    /// stops that had focus before, newest first
    pub history: VecDeque<ItemWeak>,
    /// the focus the engine saw last, and where it was
    pub last: ItemWeak,
    pub last_place: Option<std::rc::Rc<Place>>,
    /// watchdog ticks in a row that found the focus out of reach
    pub lost: u8,
    pub last_trap: ItemWeak,
    /// the stop under the last pointer press
    pub anchor: ItemWeak,
    pub soon: slint::Timer,
    pub late: slint::Timer,
    pub watchdog: slint::Timer,
    pub enter: slint::Timer,
}

impl Win {
    pub fn push_history(&mut self, item: &ItemRc) {
        self.history.retain(|h| h.upgrade().is_some_and(|h| h != *item));
        self.history.push_front(item.downgrade());
        self.history.truncate(HISTORY);
    }
}

#[derive(Default)]
pub struct St {
    /// keys used last (focus shows); false: touch or mouse
    pub keys: bool,
    pub wins: Vec<Win>,
}

thread_local! {
    pub static ST: RefCell<St> = RefCell::default();
}

pub fn key(w: &slint::Window) -> usize {
    Rc::as_ptr(&WindowInner::from_pub(w).window_adapter()) as *const () as usize
}

/// Runs `f` on the window's state (None: not registered). `f` must not call back into Slint code
/// that may re-enter the engine.
pub fn with<R>(w: &slint::Window, f: impl FnOnce(&mut Win) -> R) -> Option<R> {
    let k = key(w);
    ST.with(|s| s.borrow_mut().wins.iter_mut().find(|x| x.key == k).map(f))
}

pub fn keys() -> bool {
    ST.with(|s| s.borrow().keys)
}

/// Switch modality; every window shows or hides its focus.
pub fn set_keys(on: bool) {
    let changed = ST.with(|s| std::mem::replace(&mut s.borrow_mut().keys, on) != on);
    if changed {
        for f in visible_setters() {
            f(on);
        }
    }
}

fn visible_setters() -> Vec<Rc<dyn Fn(bool)>> {
    ST.with(|s| {
        let mut s = s.borrow_mut();
        s.wins.retain(|w| w.adapter.strong_count() > 0);
        s.wins.iter().map(|w| w.on_visible.clone()).collect()
    })
}

/// The window behind a registered key.
pub fn window(key: usize) -> Option<Rc<dyn WindowAdapter>> {
    ST.with(|s| s.borrow().wins.iter().find(|w| w.key == key).and_then(|w| w.adapter.upgrade()))
}
