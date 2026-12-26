//! Slint platform for the Taunus shell: every Slint window is a wlr-layer-shell surface.
//!
//! Rendering: EGL (libEGL loaded at runtime) + Slint's FemtoVG OpenGL renderer, one context per
//! surface, paced by wl_surface frame callbacks. Input: touch and pointer go to Slint as pointer
//! events (first finger); a window can take raw multi-touch with [`Layer::set_touch_handler`]. Keys
//! go to the surface with keyboard focus (`keyboard.rs`).
//!
//! ```ignore
//! taunus_wl::init()?;
//! let pill = taunus_wl::with_layer(LayerSpec { .. }, || Pill::new())?;
//! pill.show()?;
//! slint::run_event_loop()?;
//! ```
mod event_loop;
mod gl;
mod keyboard;
mod layer_surface;
mod loop_proxy;
mod platform;
mod pointer;
mod seat;
mod spec;
mod state;
mod touch;
mod window;

pub use keyboard::{dispatch_key, set_key_filter, set_pointer_hook, KeyEv, KeyKind};
pub use platform::{init, init_isolated, screen_size};
pub use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer as LayerKind};
pub use spec::{with_layer, LayerSpec};
pub use touch::Touch;
pub use window::{frame_count, layer, render_us, Layer};

use smithay_client_toolkit as sctk;
