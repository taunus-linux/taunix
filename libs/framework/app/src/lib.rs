//! The framework for Taunus apps. An app writes a window (Slint) and an entrypoint; this crate does
//! the rest: language, app ID, form factor, focus engine and keys, on-screen keyboard, the
//! wallpaper's colours, devtools.
//!
//! ```ignore
//! // src/main.rs
//! taunus_app::main!(Hello, HelloWindow);
//!
//! struct Hello;
//! impl taunus_app::App for Hello {
//!     type Window = HelloWindow;
//!     fn create(ui: &HelloWindow, _cx: &taunus_app::Context) -> Self {
//!         ui.on_greet(|| println!("hello"));
//!         Hello
//!     }
//! }
//! ```
//!
//! The app's `build.rs` is `taunus_app_build::compile();` and its Cargo.toml has
//! `[package.metadata.taunus]` (see `docs/APPS.md`). The window's Slint file imports the design
//! system with `import { Page, Button } from "@taunus/index.slint";`.
pub use serde_json::{self, json};
pub use slint::*;
pub use taunus_i18n::{t, tn};

mod app;
mod run;
mod shot;
pub mod state;

pub use app::{App, Context};
#[doc(hidden)]
pub use run::{__look_or_log, __window_size};
#[doc(hidden)]
pub use shot::__Shot;

#[doc(hidden)]
pub use taunus_core as __core;
#[doc(hidden)]
pub use taunus_devtools as __devtools;
#[doc(hidden)]
pub use taunus_i18n as __i18n;
#[doc(hidden)]
pub use taunus_theme as __theme;
