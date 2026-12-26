//! Glass wallpapers, rendered on the device (replaces the host-side gen-wallpapers.py).
//!
//! A vivid colour field with soft colour blobs, and frosted wavy glass panes on top that refract,
//! tint and blur what is behind them (bright rims, sheen, soft shadow). Three colours per frame
//! that belong together, on a deep background in the main hue. Deterministic per seed.
//!
//! Settings may choose a plain colour or a picture from ~/Pictures/Backgrounds instead (`source`).
//!
//! `ensure(seed, w, h)` renders once and caches `<seed>-<w>x<h>.png`, `...-blur.png` (half size)
//! and `...json` (palette) in ~/.cache/taunus/wallpaper.

mod blob;
mod colour;
mod panes;
mod par;
mod planes;
mod render;
mod rng;
mod text_dim;
pub use colour::*;
pub use planes::gauss;
pub use render::{blurred, render, Image};
pub use rng::Rng;
pub use text_dim::{text_dim, TEXT_DIM};

#[cfg(feature = "device")]
mod cache;
#[cfg(feature = "device")]
pub use cache::*;
#[cfg(feature = "device")]
mod png_file;
#[cfg(feature = "device")]
pub use png_file::*;
#[cfg(feature = "device")]
mod picture;
#[cfg(feature = "device")]
pub use picture::*;
#[cfg(feature = "device")]
mod source;
#[cfg(feature = "device")]
pub use source::*;
