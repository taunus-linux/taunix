//! Back (Escape) is delivered by the engine: Slint's window accepts every Escape itself (to close its own
//! PopupWindows), so after dispatch there is no telling whether an element handled it.
use crate::{nav, state, tree};
use i_slint_core::input::{InternalKeyEvent, KeyEventResult, KeyEventType};
use i_slint_core::platform::Key;
use i_slint_core::window::WindowInner;

/// Offer Escape to the focus and its ancestors as Slint would (capture from the top, then bubbling up).
/// None: a Slint PopupWindow is open, Slint must deliver it.
fn deliver(w: &slint::Window) -> Option<bool> {
    let inner = WindowInner::from_pub(w);
    if !inner.active_popups().is_empty() {
        return None;
    }
    let mut ev = InternalKeyEvent { event_type: KeyEventType::KeyPressed, ..Default::default() };
    ev.key_event.text = Key::Escape.into();
    let adapter = inner.window_adapter();
    let mut chain = Vec::new();
    let mut cur = nav::focused(w);
    while let Some(c) = cur {
        cur = tree::parent(&c);
        chain.push(c);
    }
    let accepted = chain.iter().rev().any(|i| {
        i.borrow().as_ref().capture_key_event(&ev, &adapter, i) == KeyEventResult::EventAccepted
    }) || chain
        .iter()
        .any(|i| i.borrow().as_ref().key_event(&ev, &adapter, i) == KeyEventResult::EventAccepted);
    inner.ensure_tree_instantiated();
    Some(accepted)
}

/// A Back press. False: Slint must deliver it.
pub fn press(w: &slint::Window) -> bool {
    match deliver(w) {
        None => false,
        Some(true) => {
            crate::hook::settle_soon(w);
            true
        }
        Some(false) => {
            if !nav::leave_pane(w) {
                if let Some(back) = state::with(w, |s| s.back.clone()) {
                    back();
                }
            }
            true
        }
    }
}
