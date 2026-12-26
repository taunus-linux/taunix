//! The wire contract between the Taunus phone app and a device (docs/COMPANION.md, section 1.8).
//! Sans-IO: the caller owns the sockets and the TLS connection and passes bytes through
//! [`frame::LineDecoder`].
//!
//! - [`message`]: the JSON lines of the control channel
//! - [`role`]: which role may call and receive what over which link (enforced by taunus-linkd)
//! - [`api`]: the parameters and results of every method and event
//! - [`transfer`]: the header lines of a file transfer connection
//! - [`pake`]: SPAKE2 over the 6 digit code, bound to the TLS connection
//! - [`discovery`], [`uri`]: how a device is found, and the QR code
//! - `tls` (feature `tls`): certificates and rustls configurations

pub mod api;
pub mod discovery;
pub mod error;
pub mod fingerprint;
pub mod frame;
pub mod message;
pub mod pake;
pub mod role;
#[cfg(feature = "tls")]
pub mod tls;
pub mod transfer;
pub mod uri;

pub use error::{Code, Error};
pub use fingerprint::Fingerprint;
pub use frame::{LineDecoder, MAX_LINE};
pub use message::{DeviceInfo, ToDevice, ToPhone};
pub use role::{Link, Role};

/// The protocol version both sides say in `hello`.
pub const VERSION: u32 = 1;
/// Digits of the code shown on the device.
pub const CODE_DIGITS: usize = 6;

/// Six ASCII digits.
pub fn code_ok(code: &str) -> bool {
    code.len() == CODE_DIGITS && code.bytes().all(|b| b.is_ascii_digit())
}
