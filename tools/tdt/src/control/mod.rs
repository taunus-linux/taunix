//! Remote control: the PC shows the device's screen and sends mouse and keyboard input.
//!
//! One long `control` request. Client -> device: Stdin frames holding text lines (see [`command`]).
//! Device -> client: one Data frame (a JPEG) per `frame` request, so frames never pile up. The
//! device side lives in [`serve`] (injection in [`device`]). The PC side is either `viewer`
//! (feature `gui`: a window mirroring the screen, `tdt mirror`) or [`capture`] (no window: this
//! computer's mouse and keyboard are grabbed and forwarded, `tdt control`).
pub mod capture;
pub mod client;
pub mod command;
pub mod device;
mod forwarder;
pub mod layout;
pub mod serve;
