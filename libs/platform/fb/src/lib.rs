//! Slint software-rendered platform for Linux framebuffer (`/dev/fb0`) + `evdev` touch.
//!
//! Used on devices without DRM/KMS (no `/dev/dri`), reading rotation and touch device name
//! from `/usr/share/taunus/device.toml` via `taunus-device`.
pub mod fb;
mod platform;
mod shared;
pub mod touch;

pub use platform::{available, init};
