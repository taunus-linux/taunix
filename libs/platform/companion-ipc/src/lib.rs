//! Between taunus-linkd and the programs of the session, JSON lines on [`SOCKET`]. The socket is
//! in a directory only taunus-linkd can write, so the session programs know what answers there;
//! linkd takes connections from the session user only (it cannot tell that user's programs apart:
//! docs/COMPANION.md, risk 2).
//!
//! A client says who it is first ([`ToLink::Hello`]). One shell and one companiond at a time: the
//! first stays. Input from phones (`remote.*`, `flow.*`) goes from linkd to the shell directly, so
//! that no other program of the session can tell the shell that input is a companion's.
mod addresses;
mod client;
mod message;
pub use addresses::addresses;
pub use client::*;
pub use message::*;

pub const SOCKET: &str = "/run/taunus-link/local.sock";
/// The longest line here (a reply to a phone is limited by the phone's own 64 KiB).
pub const MAX_LINE: usize = 256 * 1024;
