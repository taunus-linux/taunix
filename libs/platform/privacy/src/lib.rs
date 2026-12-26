//! Which privacy-relevant hardware is being used right now.
//!
//! All checks read what the kernel says (ALSA stream state, sensor power state, who holds the
//! video device open), never what an app claims. Each takes the root directories as arguments so
//! the tests can feed fake trees.
use std::path::Path;

mod camera;
mod location;
mod mic;
mod report;
mod tree;

pub use camera::{camera_active, camera_nodes, open_by_other, sensor_powered};
pub use location::{gpsd_client, GeoClue};
pub use mic::{is_passive_listener, mic_active, mic_in_use, pw_capture_in_use, PASSIVE_LISTENERS};

use report::or_report;

pub const ASOUND: &str = "/proc/asound";
pub const SYS: &str = "/sys";
pub const PROC: &str = "/proc";
pub const GPSD_PORT: u16 = 2947;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub mic: bool,
    pub camera: bool,
    pub location: bool,
}

/// Polls everything.
#[derive(Default)]
pub struct Sensors {
    geo: GeoClue,
    /// camera sensor drivers, from the device profile (read on the first poll)
    drivers: Option<Vec<String>>,
}

impl Sensors {
    /// What is in use now. Blocks: runs `pw-dump` and scans /proc.
    pub fn read(&mut self) -> State {
        let (sys, proc) = (Path::new(SYS), Path::new(PROC));
        let drivers = self.drivers.get_or_insert_with(|| {
            let profile = taunus_device::get().map(|p| p.camera.sensor_drivers.clone());
            // once: the drivers are kept
            or_report(profile, "device profile", &mut false, |m| eprintln!("{m}"))
        });
        State {
            mic: mic_in_use(Path::new(ASOUND)),
            camera: camera_active(sys, proc, std::process::id(), drivers),
            location: gpsd_client(proc) || self.geo.in_use(),
        }
    }
}
