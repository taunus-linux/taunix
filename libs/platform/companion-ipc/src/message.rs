use serde::{Deserialize, Serialize};
use serde_json::Value;
use taunus_companion_proto::api::{Phone, RoleInfo};
use taunus_companion_proto::transfer::Header;
use taunus_companion_proto::{Error, Role};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    /// the shell: code and pairing cards, input from phones
    Shell,
    /// taunus-companiond: everything else a phone asks
    Companion,
    /// Settings > Phones
    Settings,
}

/// A phone that is connected and has a role.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    pub conn: u64,
    /// SHA-256 of its certificate, hex
    pub id: String,
    pub name: String,
    pub role: Role,
    pub bluetooth: bool,
}

/// The code to show (with the QR code of `uri`) for `seconds`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CodeCard {
    pub code: String,
    pub uri: String,
    pub seconds: u32,
}

/// "Pair `name`?" then the passcode; the proof is `attest companion.pair <nonce> <passcode>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairCard {
    pub conn: u64,
    pub name: String,
    pub nonce: String,
}

/// The purpose of the passcode proof that pairs a phone.
pub const PAIR_PURPOSE: &str = "companion.pair";

/// A phone's request that linkd found allowed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub conn: u64,
    /// answer with [`ToLink::Reply`] when there is one
    pub id: Option<u32>,
    pub role: Role,
    pub bluetooth: bool,
    pub m: String,
    pub p: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdminState {
    /// "Phone access": off stops both listeners
    pub access: bool,
    pub phones: Vec<Phone>,
}

/// linkd to a client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromLink {
    /// (shell, companiond) who is connected now
    Phones(Vec<Peer>),
    /// (shell) show or take down the code card
    Code(Option<CodeCard>),
    /// (shell) show or take down the pairing card
    Pair(Option<PairCard>),
    Request(Request),
    /// this connection is gone: release its keys, forget what it asked for
    Gone(u64),
    /// (companiond) a file transfer: connect again with [`ToLink::Transfer`] and speak the
    /// transfer protocol
    Transfer {
        conn: u64,
        header: Header,
    },
    /// (companiond) the answer to [`ToLink::PhoneAccess`] and similar, and what the Phones page
    /// shows (Settings)
    Admin(AdminState),
}

/// What the session knows and linkd tells phones ([`RoleInfo`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub name: String,
    pub form: String,
    pub lang: String,
    pub seed: u64,
    pub hue: Option<f32>,
    pub font: String,
}

impl Info {
    pub fn role_info(&self, role: Role, id: String, build: String) -> RoleInfo {
        RoleInfo {
            role,
            id,
            build,
            lang: self.lang.clone(),
            seed: self.seed,
            hue: self.hue,
            font: self.font.clone(),
            addresses: Vec::new(),
            port: None,
        }
    }
}

/// A client to linkd.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToLink {
    /// the first line
    Hello(ClientKind),
    /// the first line of a transfer's own connection; raw transfer protocol follows
    Transfer(u64),
    /// (shell) on connecting and on change
    State {
        passcode: bool,
        setup_done: bool,
    },
    /// (companiond)
    Info(Info),
    /// (shell) the user closed the code card
    CodeDismissed,
    /// (shell) the proof of the passcode for [`PairCard`]
    PairToken {
        conn: u64,
        token: String,
    },
    /// (shell, debug builds without a passcode) a tap said yes
    PairTap {
        conn: u64,
    },
    /// (shell) "declined", "timeout", "busy", "failed"
    PairFailed {
        conn: u64,
        reason: String,
    },
    Reply {
        conn: u64,
        id: u32,
        ok: Option<Value>,
        err: Option<Error>,
    },
    /// an event for every phone whose role receives it, or only for `conn`
    Event {
        name: String,
        p: Value,
        conn: Option<u64>,
    },
    /// (Settings) ask for [`FromLink::Admin`]
    Admin,
    /// (Settings)
    RemovePhone(String),
    /// (Settings)
    PhoneAccess(bool),
}
