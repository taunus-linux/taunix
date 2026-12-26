//! Skills: Ruby programs the assistant may call (docs/SKILLS.md). This crate holds what more than
//! one program needs: the bundle digest that is signed (`bundle`, also used by xtask to sign), its
//! check (`verify`), the client of taunus-skillsd that the assistants use to list and call tools
//! (`client`), and their check of claims no tool backs up (`honest`).
pub mod bundle;
#[cfg(feature = "client")]
pub mod client;
pub mod honest;
#[cfg(feature = "verify")]
pub mod verify;

/// The signature of a bundle, next to its files.
pub const SIG_FILE: &str = "skill.sig";
/// The manifest of a bundle.
pub const MANIFEST: &str = "skill.json";
/// The public half of the skill signing key in the image (raw 32 bytes, base64).
pub const KEY_FILE: &str = "/usr/share/taunus/skill-key.pub";
/// Where the image's skills are (root-owned).
pub const SYSTEM_DIR: &str = "/usr/share/taunus/skills";
