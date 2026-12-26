//! When taunus-datamount formats the user partition. Only ever on a first boot of a new image, or
//! when the user asked for it (factory reset, `cargo xtask deploy --wipe-data`).

/// Before mounting: the partition has a filesystem with the profile's data label, or not.
#[derive(Debug, PartialEq)]
pub enum Before {
    Mount,
    /// a fresh install: no filesystem yet
    Format,
    /// no filesystem, but this is not a first boot: never format then
    Refuse,
}

pub fn before_mount(has_fs: bool, firstboot: bool) -> Before {
    match (has_fs, firstboot) {
        (true, _) => Before::Mount,
        (false, true) => Before::Format,
        (false, false) => Before::Refuse,
    }
}

/// After mounting: why to format it again, if at all. `reset`: the factory reset marker
/// (/data/.factory-reset, only root can write /data); `wipe`: the marker `cargo xtask deploy
/// --wipe-data` puts next to the new image, which counts only on that image's first boot (so it
/// cannot wipe anything later).
pub fn reformat(reset: bool, wipe: bool, firstboot: bool) -> Option<&'static str> {
    if reset {
        Some("factory reset")
    } else if wipe && firstboot {
        Some("the update asked for a fresh user partition")
    } else {
        None
    }
}

/// Directories bind-mounted from /data (seeded from the image on first use): kept across updates,
/// so Wi-Fi networks and Bluetooth pairings (remotes, speakers, phones) survive reflashing the
/// system partition.
pub const PERSISTENT: &[&str] = &["home", "root", "var/lib/iwd", "var/lib/bluetooth", "var/log"];
/// Of those, only root's.
pub const PRIVATE: &[&str] = &["root", "var/lib/iwd", "var/lib/bluetooth"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_only_on_first_boot_or_when_asked() {
        assert_eq!(before_mount(true, false), Before::Mount);
        assert_eq!(before_mount(true, true), Before::Mount);
        assert_eq!(before_mount(false, true), Before::Format);
        assert_eq!(before_mount(false, false), Before::Refuse);

        assert_eq!(reformat(false, false, false), None);
        assert_eq!(reformat(false, false, true), None);
        assert!(reformat(true, false, false).is_some());
        assert!(reformat(true, true, true).unwrap().contains("factory"));
        // the wipe marker only on the first boot of the image that brought it
        assert!(reformat(false, true, true).is_some());
        assert_eq!(reformat(false, true, false), None);
    }
}
