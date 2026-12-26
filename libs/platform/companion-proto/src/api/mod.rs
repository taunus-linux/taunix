//! Parameters (`p`) and results (`ok`) of the methods, and event payloads. A method not listed with
//! a type takes `{}` and answers `{}` ([`Empty`]). Unknown fields are ignored; a field with a
//! default may be left out.
mod auth;
mod files;
mod network;
mod remote;
mod services;
mod settings;
mod setup;
pub use auth::*;
pub use files::*;
pub use network::*;
pub use remote::*;
pub use services::*;
pub use settings::*;
pub use setup::*;

/// `{}`
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Empty {}

#[cfg(test)]
mod tests;
