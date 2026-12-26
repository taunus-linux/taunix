//! The device profile: every fact about the hardware the apps and services use (display, keys,
//! storage, USB, audio, camera). One TOML file per device (devices/<id>/device.toml in the source
//! tree), shipped in the image as /usr/share/taunus/device.toml; nothing else in the programs is
//! specific to a device.
//!
//! `get()` reads it once per process. `$TAUNUS_DEVICE_PROFILE` points elsewhere (PC previews,
//! tests).
mod camera;
mod display;
mod form;
mod keys;
mod load;
mod peripherals;
mod profile;
#[cfg(test)]
mod tests;

pub use camera::{Camera, Capture};
pub use display::{Display, Refresh, Touch};
pub use form::FormFactor;
pub use keys::{Code, Keys};
pub use load::{get, path, Error, ENV, PATH};
pub use peripherals::{Audio, Storage, Usb};
pub use profile::Profile;
