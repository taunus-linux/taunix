//! Shared parts of tdt (host CLI) and tdtd (device daemon): wire protocol, keys, touch sequences,
//! remote control.
pub mod control;
pub mod inject;
pub mod keys;
pub mod layout;
pub mod proto;
pub mod seq;
pub mod typing;
#[cfg(feature = "gui")]
pub mod viewer;
pub mod wl;
