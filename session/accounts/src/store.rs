//! accounts.json: loading, saving and finding accounts.
use crate::{google, json_file, ollama, Account};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Store {
    #[serde(default)]
    pub accounts: Vec<Account>,
    /// Azure app (public client, device code allowed) used for Microsoft sign-in;
    /// TAUNUS_MS_CLIENT_ID overrides it
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub microsoft_client_id: String,
    #[serde(default)]
    pub next_id: u64,
    /// the user removed the Ollama account found on the computer: not added again (debug builds)
    #[serde(default)]
    pub ollama_auto_off: bool,
}

impl Store {
    pub fn file() -> std::path::PathBuf {
        taunus_core::paths::config_dir().join("accounts.json")
    }

    pub fn load() -> Store {
        json_file::read(&Self::file())
    }

    pub fn save(&self) {
        json_file::write(&Self::file(), self, true);
    }

    pub fn add(&mut self, mut a: Account) -> u64 {
        self.next_id = self.next_id.max(self.accounts.iter().map(|a| a.id).max().unwrap_or(0)) + 1;
        a.id = self.next_id;
        self.accounts.push(a);
        self.next_id
    }

    pub fn get(&mut self, id: u64) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    /// The Ollama account to use: one the user typed in before the one found on the computer.
    pub fn ollama(&self) -> Option<&Account> {
        let mut o: Vec<&Account> = self.accounts.iter().filter(|a| a.kind == "ollama").collect();
        o.sort_by_key(|a| a.url == ollama::AUTO);
        o.first().copied()
    }

    pub fn of_kind(&self, kind: &str) -> Option<&Account> {
        self.accounts
            .iter()
            .find(|a| a.kind == kind && (!a.secret.is_empty() || !a.refresh.is_empty()))
    }

    pub fn ms_client_id(&self) -> String {
        std::env::var("TAUNUS_MS_CLIENT_ID")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.microsoft_client_id.clone())
    }

    pub fn clients(&self) -> Clients {
        Clients { microsoft: self.ms_client_id(), google: google::Client::built_in() }
    }
}

/// The app registrations needed to sign in to services.
#[derive(Clone, Debug, Default)]
pub struct Clients {
    pub microsoft: String,
    pub google: google::Client,
}
