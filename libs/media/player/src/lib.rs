//! Playing one sound file: pause, seek, position. The file is decoded here and handed to `pw-play`
//! as raw samples (`sink`), so it stops at once and starts where it was.
mod decode;
mod engine;
mod info;
mod playback;
mod sink;

pub use engine::{Player, Status};
pub use info::{info, Info};
pub use sink::{Open, Sink};

/// File endings that play.
pub const EXTENSIONS: [&str; 8] = ["aac", "flac", "m4a", "mp3", "oga", "ogg", "wav", "m4b"];
