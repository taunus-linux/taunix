//! The events of the last sync, kept on disk for the next start.
use crate::Daemon;
use std::path::PathBuf;
use taunus_accounts::*;

fn cache_file() -> PathBuf {
    taunus_core::paths::cache_dir().join("calendar-events.json")
}

pub fn load() -> Vec<Event> {
    json_file::read(&cache_file())
}

impl Daemon {
    pub(crate) fn save_cache(&self) {
        json_file::write(&cache_file(), &self.events, false);
    }
}
