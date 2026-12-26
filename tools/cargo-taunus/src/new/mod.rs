//! `cargo taunus new`: a starter project. Without a folder, in a terminal, it asks (wizard.rs);
//! with one, the flags say it all (scripts, tests; command.rs). Kinds: a GUI app (Rust, Ruby), a
//! service (a background program other programs talk to over a socket) and a skill for the
//! assistant (Ruby), each in its languages (templates.rs).
mod command;
mod plan;
mod templates;
mod wizard;

pub use command::run;
use plan::{default_checkout, Kind, Lang, Plan, Sdk, DEFAULT_GIT};
