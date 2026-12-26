//! The Bluetooth speaker: phones playing here. WirePlumber offers that by default (image/rootfs, wireplumber).
//! Switched off, a fragment in the user's config replaces the roles (headphones keep working); WirePlumber reads
//! it when it starts.
use std::path::Path;

/// below the user's config directory
const FILE: &str = "wireplumber/wireplumber.conf.d/20-taunus-cast.conf";
/// `override.`: without it the list would be added to the system's
const OFF: &str = "# written by taunus-castd (Settings > Casting): not a Bluetooth speaker
monitor.bluez.properties = {
    override.bluez5.roles = [ a2dp_source ]
}
";

/// Make the config below `config` say `on`. True when that changed it.
pub fn set(config: &Path, on: bool) -> std::io::Result<bool> {
    let file = config.join(FILE);
    let now = std::fs::read_to_string(&file).ok();
    match (on, now) {
        (true, Some(_)) => std::fs::remove_file(&file)?,
        (false, now) if now.as_deref() != Some(OFF) => {
            taunus_core::paths::write_atomic(&file, OFF.as_bytes(), None)?
        }
        _ => return Ok(false),
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_when_switched() {
        let d = std::env::temp_dir().join(format!("taunus-cast-bt-{}", std::process::id()));
        let file = d.join(FILE);
        assert!(!set(&d, true).unwrap(), "on is the system's default: nothing written");
        assert!(!file.exists());
        assert!(set(&d, false).unwrap());
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("override.bluez5.roles = [ a2dp_source ]"));
        assert!(!set(&d, false).unwrap());
        assert!(set(&d, true).unwrap());
        assert!(!file.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
