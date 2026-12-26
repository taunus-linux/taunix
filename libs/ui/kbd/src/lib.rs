//! Data of Taunus's on-screen keyboard (the UI and the virtual-keyboard typing live in the shell).
//!
//! Text is typed as a physical US keyboard would: the virtual keyboard sends the `us(altgr-intl)`
//! keymap once, then evdev key codes plus modifier masks. AltGr gives the accents (ä ö ü ß é ñ €).
mod accents;
mod keys;
mod layout;
#[cfg(test)]
mod tests;

pub use accents::*;
pub use keys::*;
pub use layout::*;
