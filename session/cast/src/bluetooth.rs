//! The Bluetooth speaker: phones playing here. WirePlumber offers that by default (image/rootfs,
//! wireplumber). Switched off, a fragment in the user's config replaces the roles (headphones keep
//! working); WirePlumber reads it when it starts.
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
    if on {
        // removed without reading it first: whatever is in it, it must go
        return match std::fs::remove_file(&file) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        };
    }
    if std::fs::read_to_string(&file).ok().as_deref() == Some(OFF) {
        return Ok(false);
    }
    taunus_core::paths::write_atomic(&file, OFF.as_bytes(), None)?;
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

    #[test]
    fn switched_on_removes_an_unreadable_fragment() {
        let d = std::env::temp_dir().join(format!("taunus-cast-bt-bad-{}", std::process::id()));
        let file = d.join(FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, [0xff, 0xfe]).unwrap();
        assert!(set(&d, true).unwrap());
        assert!(!file.exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
