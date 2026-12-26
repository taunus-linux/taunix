//! Where Slint's events and pointer presses meet the engine: after Slint handled a key (the window
//! event hook), and touch or mouse presses.
use crate::keys::{classify, Class};
use crate::window::{registered, settle_soon};
use crate::{nav, state, tree};
use i_slint_core::items::AccessibleRole;
use i_slint_core::platform::{
    PlatformError, WindowAdapter, WindowEvent, WindowEventDispatchResult,
};
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Install the post-dispatch hook once per thread (after the Slint platform exists). Keeps a
/// previous hook. A failure is logged: arrow keys would then not move the focus. A later call tries
/// again.
pub fn install_hook() {
    if let Err(e) = try_install_hook() {
        eprintln!("taunus-focus: cannot install the window event hook: {e}");
    }
}

fn try_install_hook() -> Result<(), PlatformError> {
    if INSTALLED.with(|i| i.get()) {
        return Ok(());
    }
    let prev = i_slint_core::context::set_window_event_hook(None)?;
    let hook =
        move |a: &Rc<dyn WindowAdapter>, ev: &WindowEvent, res: WindowEventDispatchResult| {
            if let Some(p) = &prev {
                p(a, ev, res.clone());
            }
            after(a.window(), ev, res);
        };
    i_slint_core::context::set_window_event_hook(Some(Box::new(hook)))?;
    INSTALLED.with(|i| i.set(true));
    Ok(())
}

/// A touch or mouse press at `pos`: focus hides; the stop there becomes the anchor for the next
/// key.
pub fn pointer(w: &slint::Window, pos: slint::LogicalPosition) {
    state::set_keys(false);
    if !registered(w) {
        return;
    }
    let scan = tree::Scan::of(w);
    let hit = scan.stops.iter().rev().find(|s| s.rect.contains(pos.x, pos.y));
    // a wheel drags vertically: the page's Flickable must not take the gesture, and it decides
    // before the wheel even sees the press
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_without_a_platform_is_an_error() {
        assert!(matches!(try_install_hook(), Err(PlatformError::NoPlatform)));
        assert!(!INSTALLED.with(|i| i.get()));
    }
}
