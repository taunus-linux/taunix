//! Keyboard and remote navigation for every Taunus Slint window: spatial focus moves (D-pad,
//! arrows), default focus and restore, modal traps, Back, scrolling, and when focus shows (keys) or
//! hides (touch).
//!
//! Windows are registered once (`taunus_theme::attach!` does it). Theme widgets are FocusScopes;
//! the engine moves between them. Element ids mark special containers: `focus-trap` (modal: only
//! stops inside the topmost one count), `focus-default` (default focus), `focus-group` (a sidebar
//! or list that is entered at its selected or last used stop), `focus-pane` (such a group, and Back
//! inside returns focus to where it came from), `focus-reveal` (the area scrolled into view with
//! the focused stop).
//!
//! Default focus, in order: the current focus if valid; a container that took the focus (a page
//! that opened): its first stop; the stop nearest a focus that was removed; history;
//! `focus-default`; a selected stop; the first stop.
mod back;
mod hook;
pub mod keys;
mod nav;
pub mod pick;
mod place;
mod pre_key;
mod scroll;
mod state;
mod tree;
mod window;
#[cfg(feature = "winit")]
pub mod winit;

pub use hook::{install_hook, note_key, pointer, release, set_hold};
pub use pre_key::{pre_key, send_key};
pub use window::{enter, register, set_back, settle_soon};

/// A direction of focus movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// What happened to a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Press,
    Repeat,
    Release,
}

/// Whether a key goes on to Slint (`Pass`) or the engine consumed it (`Swallow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Swallow,
}

/// Move one step (a widget that rejected an arrow, `Focus.step`). False: nothing to move to or
/// scroll.
pub fn step(w: &slint::Window, d: Dir) -> bool {
    nav::step(w, d, false)
}

/// Make sure the focus is somewhere sensible now.
pub fn settle(w: &slint::Window) {
    nav::settle(w)
}

/// Forget the history and focus the default stop (Home on home).
pub fn reset(w: &slint::Window) {
    nav::reset(w)
}

/// Keys were used last: focus is shown.
pub fn keys_visible() -> bool {
    state::keys()
}

/// The accessible label of the focused stop (or the first label inside it).
pub fn focused_label(w: &slint::Window) -> Option<String> {
    fn first(i: &i_slint_core::item_tree::ItemRc) -> Option<String> {
        tree::label(i).or_else(|| tree::children(i).find_map(|c| first(&c)))
    }
    let f = nav::focused(w)?;
    let scan = tree::Scan::of(w);
    let stop = scan.stop_of(&f).map(|i| scan.stops[i].item.clone()).unwrap_or(f);
    first(&stop)
}
