//! taunus-linkd: the companion app's way into the device. It owns the device's key and the list of phones in
//! /data/link (the session user has no access), runs the Bluetooth and TCP listeners, TLS, the code and pairing,
//! enforces the role of every request, and passes what is allowed to the shell and taunus-companiond. No device
//! logic of its own. docs/COMPANION.md.
pub mod conn;
pub mod discover;
pub mod hub;
pub mod l2cap;
pub mod local;
pub mod serve;
pub mod store;

/// The user taunus-linkd runs as (firstboot makes it).
pub const USER: &str = "taunus-link";
/// The session user, the only one taken on the local socket.
pub const SESSION_UID: u32 = 1000;
