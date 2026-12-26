//! The speaker's first volume.
use crate::TAG;
use std::time::Duration;
use taunus_device::Profile;
use taunus_system::log;

/// The driver starts the speaker at 0: set the profile's volume once per boot (only then: after
/// that it is the user's). amixer, not ALSA bindings: it runs once.
pub fn set_initial(p: &Profile) {
    let Some(a) = &p.audio else { return };
    let (Some(v), control) = (a.initial_volume, a.volume_control.as_deref().unwrap_or("Master"))
    else {
        return;
    };
    let marker = std::path::Path::new("/run/taunus-hwd.volume");
    if marker.exists() {
        return;
    }
    for _ in 0..30 {
        if std::path::Path::new("/proc/asound").join(&a.card).exists() {
            let out = std::process::Command::new("amixer")
                .args(["-c", &a.card, "sget", control])
                .output();
            let Some(out) = out.ok().filter(|o| o.status.success()) else { break };
            let now = taunus_system::hwd::amixer_percents(&String::from_utf8_lossy(&out.stdout));
            if taunus_system::hwd::needs_initial_volume(&now) {
                log(TAG, &format!("{} {control}: {v}%", a.card));
                let set = std::process::Command::new("amixer")
                    .args(["-q", "-c", &a.card, "-M", "sset", control, &format!("{v}%")])
                    .status();
                if !set.is_ok_and(|s| s.success()) {
                    log(TAG, &format!("{} {control}: setting the volume failed", a.card));
                }
            }
            let _ = std::fs::write(marker, "");
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    log(TAG, &format!("{}: no such sound card or no {control} control", a.card));
}
