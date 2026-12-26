//! Taunus logic shared by the shell, Settings and Setup. No GUI code here.
//!
//! Every file format matches what the Python UI wrote (settings.json, passcode, tdt-authorized),
//! so old and new programs can run side by side during the move.
taunus_i18n::load!();
pub mod apps;
pub mod attest;
pub mod authd;
pub mod control;
pub mod form;
pub mod hw;
pub mod keyboard;
pub mod lifecycle;
pub mod motion;
pub mod passcode;
pub mod paths;
pub mod rootdebug;
pub mod settings;
pub mod settings_ipc;
pub mod setup_link;
pub mod tdt;
pub mod time;

/// Built with BUILD_TYPE=debug (feature `debug-build`): rooted debugging is easier to turn on
/// (taunus-authd).
pub const DEBUG_BUILD: bool = cfg!(feature = "debug-build");
/// In every program that prints [`build_type`]: `cargo xtask check` finds the build type in the
/// binaries.
const BUILD_MARK: &str =
    if DEBUG_BUILD { "taunus-build-type=debug" } else { "taunus-build-type=release" };

/// "debug" or "release" (read from the mark at run time, so the mark stays in the binary).
pub fn build_type() -> &'static str {
    let m = std::hint::black_box(BUILD_MARK);
    m.split_once('=').map_or(m, |(_, t)| t)
}

/// Shell window app ids.
pub const SHELL_APP_ID: &str = "org.taunus.Shell";
pub const SETTINGS_APP_ID: &str = "org.taunus.Settings";
pub const SETUP_APP_ID: &str = "org.taunus.Setup";
/// Windows that are never "apps" (the shell's own), so nothing can pose as the launcher.
pub const IGNORED_APP_IDS: &[&str] = &[SHELL_APP_ID];
/// Desktop entries never shown on the home grid.
pub const HIDDEN_APPS: &[&str] = &["foot-server.desktop", "footclient.desktop"];
