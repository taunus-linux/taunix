//! The `err` object of a reply: `{"code":"rate","text":"..","wait":30,"reason":".."}`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Forbidden,
    Invalid,
    Unsupported,
    Busy,
    /// try again in `wait` seconds
    Rate,
    Version,
    /// file transfer with `conflict: "ask"`: there is a file of that name
    Exists,
    /// also what an unknown code from a newer peer reads as (the last variant: serde's rule)
    #[serde(other)]
    Failed,
}

/// Values of [`Error::reason`].
pub mod reason {
    /// no passcode is set: no guests, no pairing
    pub const NO_PASSCODE: &str = "no_passcode";
    /// the code on the screen is no longer valid: `code.start` again
    pub const CODE_EXPIRED: &str = "code_expired";
    /// the typed code is wrong
    pub const WRONG_CODE: &str = "wrong_code";
    /// this change needs the passcode on the device: use `flow.open` with the flow in `text`
    pub const NEEDS_FLOW: &str = "needs_flow";
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Error {
    pub code: Code,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Error {
    pub fn new(code: Code, text: impl Into<String>) -> Error {
        Error { code, text: text.into(), wait: None, reason: None }
    }
    pub fn because(mut self, reason: &str) -> Error {
        self.reason = Some(reason.into());
        self
    }
    pub fn forbidden() -> Error {
        Error::new(Code::Forbidden, "not allowed")
    }
    pub fn invalid(text: impl Into<String>) -> Error {
        Error::new(Code::Invalid, text)
    }
    pub fn unsupported(text: impl Into<String>) -> Error {
        Error::new(Code::Unsupported, text)
    }
    pub fn failed(text: impl Into<String>) -> Error {
        Error::new(Code::Failed, text)
    }
    pub fn busy() -> Error {
        Error::new(Code::Busy, "busy")
    }
    pub fn rate(wait: u64) -> Error {
        Error { code: Code::Rate, text: "too many tries".into(), wait: Some(wait), reason: None }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.text)
    }
}

impl std::error::Error for Error {}
