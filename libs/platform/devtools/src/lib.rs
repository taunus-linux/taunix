//! Developer options that live inside every Taunus Slint app.
//!
//! - **Layout bounds** (Settings > Developer, like Android's "Show layout bounds"): every element's
//!   rectangle is outlined on top of the frame; touch areas in blue, everything else in red.
//! - **Layout dump**: the element tree of each visible window as Slint-like markup, with the values
//!   that are on screen right now (texts, colours, sizes) instead of the bindings. `tdt layout`
//!   collects it from every app over a socket in `$XDG_RUNTIME_DIR/taunus-devtools/`.
//! - **Rendering hooks**: a window has one rendering notifier; [`on_render`] shares it (fps
//!   counter, bounds overlay).
//!
//! An app calls [`register`] for each window once, and [`serve`] once. The element tree needs debug
//! info in the generated code (`taunus_theme::build::compile` turns it on).
mod bounds;
mod hooks;
mod props;
mod server;
mod tree;
mod windows;

pub use hooks::on_render;
pub use server::{serve, socket_dir};
pub use tree::dump;
pub use windows::{dump_all, register};
