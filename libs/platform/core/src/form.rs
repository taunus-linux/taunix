//! The form factor the UI runs as (see taunus_device::FormFactor). Read once per process, so a
//! change applies after a restart: $TAUNUS_FORM_FACTOR (PC previews, tests), else the Developer
//! override in settings.json, else the device profile, else tab.
use crate::settings::Settings;
use std::sync::OnceLock;
pub use taunus_device::FormFactor;

/// Overrides everything else ("tab" or "tv").
pub const ENV: &str = "TAUNUS_FORM_FACTOR";

/// This process's form factor.
pub fn form_factor() -> FormFactor {
    static F: OnceLock<FormFactor> = OnceLock::new();
    *F.get_or_init(|| {
        let env = std::env::var(ENV).ok();
        let profile = taunus_device::get().ok().map(|p| p.form_factor);
        resolve(env.as_deref(), Settings::load().form_factor_override(), profile)
    })
}

/// What a process started now would run as with the Developer override `setting` (None: the
/// device's own).
pub fn after_restart(setting: Option<FormFactor>) -> FormFactor {
    let env = std::env::var(ENV).ok();
    resolve(env.as_deref(), setting, taunus_device::get().ok().map(|p| p.form_factor))
}

/// The first that is set wins; anything unknown counts as unset.
pub fn resolve(
    env: Option<&str>,
    setting: Option<FormFactor>,
    profile: Option<FormFactor>,
) -> FormFactor {
    env.and_then(FormFactor::parse).or(setting).or(profile).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use FormFactor::*;

    #[test]
    fn env_then_setting_then_profile_then_tab() {
        assert_eq!(resolve(Some("tv"), Some(Tab), Some(Tab)), Tv);
        assert_eq!(resolve(Some("phone"), Some(Tv), Some(Tab)), Tv);
        assert_eq!(resolve(None, None, Some(Tv)), Tv);
        assert_eq!(resolve(None, Some(Tab), Some(Tv)), Tab);
        assert_eq!(resolve(None, None, None), Tab);
    }
}
