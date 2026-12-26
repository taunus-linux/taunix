//! LDAC from phones (Developer option, off by default). Alpine's PipeWire has only Sony's encoder;
//! the image carries the same codec plugin built with an unofficial decoder (libldacdec,
//! tools/xtask/src/ldac.rs) in its own plugin directory. WirePlumber, which runs the Bluetooth
//! codecs, looks there first while the option is on: the session's autostart starts it with
//! `SPA_PLUGIN_DIR` set to what `taunus-castd --spa-dir` prints.
use std::path::Path;

pub const DIR: &str = "/usr/lib/taunus/spa-ldac";
const SYSTEM: &str = "/usr/lib/spa-0.2";

/// The plugin path for WirePlumber; None: PipeWire's default.
pub fn spa_dir(on: bool) -> Option<String> {
    let built = Path::new(DIR).join("bluez5/libspa-codec-bluez5-ldac.so").exists();
    (on && built).then(|| format!("{DIR}:{SYSTEM}"))
}
