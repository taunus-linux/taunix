//! /etc/machine-info (the name Quick Share shows, docs/QUICKSHARE.md) says what the device's
//! profile says.
use std::path::Path;
use taunus_device::Profile;

#[test]
fn pretty_hostname_is_the_profile_name() {
    let devices = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../devices");
    for dir in std::fs::read_dir(devices)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|d| d.join("device.toml").is_file())
    {
        let profile =
            Profile::parse(&std::fs::read_to_string(dir.join("device.toml")).unwrap()).unwrap();
        let info =
            std::fs::read_to_string(dir.join("overlay/etc/machine-info")).unwrap_or_default();
        assert_eq!(info, format!("PRETTY_HOSTNAME=\"{}\"\n", profile.name), "{}", dir.display());
    }
}
