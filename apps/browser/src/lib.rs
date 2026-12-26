//! taunus-browser: web pages inside Slint apps.
//!
//! [`WebView`] starts a nested Wayland compositor ([`compositor`]) and the engine process
//! `taunus-webview` (GTK4 + WebKitGTK) as its only client. The engine's window becomes a Slint
//! image; input goes back to it. The Slint side is `ui/webview.slint` (`WebView` element +
//! `WebPage` global); [`bind!`] wires the two.
taunus_i18n::load!();
mod address;
mod bind;
pub mod compositor;
mod cursor;
pub mod engine_env;
mod view;

pub use address::normalize;
pub use cursor::Cursor;
pub use view::{Event, WebView};

/// The `ui` directory with `webview.slint`, for an embedding app's build.rs:
/// `taunus_theme::build::compile_with("ui/app.slint", &[("browser", taunus_browser::SLINT_DIR)])`
pub const SLINT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/ui");
