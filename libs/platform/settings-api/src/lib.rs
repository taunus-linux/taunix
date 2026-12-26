//! The settings by name (docs/COMPANION.md 1.8 and 2), for the companion app and the assistant's
//! skills: what each is, how much confirmation a change needs, its value, and changing it the way
//! the Settings app does.
mod access;
pub mod audio;
mod live;
mod stored;
mod table;
#[cfg(test)]
mod tests;

pub use access::{available, get, schema, set, store};
pub use table::{names, needs_flow};
