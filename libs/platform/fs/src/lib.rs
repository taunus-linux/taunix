//! Files for Taunus programs (docs/FILES.md): browsing and changing what is below one folder, normally the home,
//! and asking the user for a file (`chooser`).
pub mod chooser;
pub mod open;
mod ops;
mod root;
mod size;
mod transfer;

pub use ops::{delete, mkdir, rename};
pub use root::{Entry, Root};
pub use size::size;
pub use transfer::{clashes, transfer, Clash, OnClash, Progress};

#[derive(Debug, PartialEq)]
pub enum Error {
    /// not below the root, or hidden
    Outside,
    /// empty, with a `/`, starting with a `.`, or too long
    BadName,
    /// something of that name is there
    Exists(String),
    /// a folder into itself
    IntoItself,
    /// a socket, pipe or device
    Special(String),
    Cancelled,
    Io(String),
}

impl Error {
    pub(crate) fn io(what: &std::path::Path, e: std::io::Error) -> Error {
        let name = what.file_name().unwrap_or(what.as_os_str()).to_string_lossy();
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            return Error::Exists(name.into_owned());
        }
        Error::Io(format!("{name}: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
