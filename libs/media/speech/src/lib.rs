//! Speech recognition models for taunus-voice (Vosk's small models, one per language): the catalog, which are on
//! the device (`~/.local/share/taunus/models/vosk/<code>/`), which are used (settings.json `speech_languages`, at
//! most two: taunus-voice hears every question with both and keeps the surer; else the device language's), and
//! download / remove. taunus-voice does the downloads (they go on when Settings closes); Settings asks it over its
//! socket.
mod catalog;
mod store;

pub use catalog::{find, Model, MODELS};
pub use store::{active, chosen, dir, download, in_use, installed, remove, set_active, Progress, MAX_ACTIVE};
