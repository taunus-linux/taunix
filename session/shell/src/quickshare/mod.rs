//! Quick Share (docs/QUICKSHARE.md): the card that asks about what a phone wants to send, shows how far it is and
//! what went wrong. `ldropd` receives; here is only what is seen of it.
mod bus;
mod card;
mod flow;

pub use bus::start;
pub use card::{Phase, Share};
