//! Where the profile is and reading it, once per process.
use crate::Profile;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Where the image has the profile.
pub const PATH: &str = "/usr/share/taunus/device.toml";
/// Overrides PATH.
pub const ENV: &str = "TAUNUS_DEVICE_PROFILE";

/// Why there is no profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Profile {
    pub fn load(path: &Path) -> Result<Profile, Error> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            Error(if e.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "device profile {} is missing: the image has to ship \
                     devices/<DEVICE>/device.toml there",
                    path.display()
                )
            } else {
                format!("device profile {}: {e}", path.display())
            })
        })?;
        Profile::parse(&text).map_err(|e| Error(format!("device profile {}: {e}", path.display())))
    }
}

/// The profile's path: $TAUNUS_DEVICE_PROFILE or PATH.
pub fn path() -> PathBuf {
    std::env::var_os(ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PATH.into())
}

/// This device's profile, read once.
pub fn get() -> Result<&'static Profile, &'static Error> {
    static P: OnceLock<Result<Profile, Error>> = OnceLock::new();
    P.get_or_init(|| Profile::load(&path())).as_ref()
}
