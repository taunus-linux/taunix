//! Backlight (sysfs), volume (PipeWire via wpctl), and small process helpers.
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub struct Backlight {
    dir: Option<PathBuf>,
    max: u32,
}

impl Backlight {
    /// The device profile's display.backlight (the first one there without a profile).
    pub fn new() -> Backlight {
        let name = taunus_device::get().ok().and_then(|p| p.display.backlight.clone());
        Self::named("/sys/class/backlight", name.as_deref())
    }
    pub fn at(base: &str) -> Backlight {
        Self::named(base, None)
    }
    fn named(base: &str, name: Option<&str>) -> Backlight {
        let mut names: Vec<_> = std::fs::read_dir(base)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        names.sort();
        let dir = match name {
            Some(n) => names.into_iter().find(|p| p.file_name().is_some_and(|f| f == n)),
            None => names.into_iter().next(),
        };
        let max =
            dir.as_ref().and_then(|d| read_u32(&d.join("max_brightness"))).unwrap_or(1).max(1);
        Backlight { dir, max }
    }
    /// There is a backlight to set (a TV panel behind HDMI has none).
    pub fn present(&self) -> bool {
        self.dir.is_some()
    }
    pub fn get(&self) -> f32 {
        match &self.dir {
            Some(d) => read_u32(&d.join("brightness")).map_or(0.5, |v| v as f32 / self.max as f32),
            None => 0.5,
        }
    }
    pub fn set(&self, frac: f32) {
        if let Some(d) = &self.dir {
            let v = (frac.clamp(0.0, 1.0) * self.max as f32).round() as u32;
            if let Err(e) = std::fs::write(d.join("brightness"), v.to_string()) {
                eprintln!("taunus: backlight: {e}");
            }
        }
    }
}

impl Default for Backlight {
    fn default() -> Self {
        Self::new()
    }
}

fn read_u32(p: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

/// Output of a short command (empty on failure).
pub fn run(cmd: &[&str]) -> String {
    Command::new(cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Start a command and forget it (reaped by a thread).
pub fn spawn(cmd: &[&str]) {
    if let Ok(mut c) = Command::new(cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || c.wait());
    }
}

/// Parse `wpctl get-volume` output: "Volume: 0.42" or "Volume: 0.42 [MUTED]" (muted reads as 0).
pub fn parse_wpctl_volume(out: &str) -> Option<f32> {
    let v = out.trim().strip_prefix("Volume:")?.split_whitespace().next()?.parse::<f32>().ok()?;
    Some(if out.contains("[MUTED]") { 0.0 } else { v.clamp(0.0, 1.0) })
}

/// Volume of the default PipeWire sink (the speaker), 0..1 on wpctl's cubic scale (like `amixer -M`).
/// The ALSA "Master" control of the pipewire plugin does not reach the sink, so it is not used.
pub fn volume_get() -> f32 {
    parse_wpctl_volume(&run(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"])).unwrap_or(0.5)
}

/// Mute or unmute the speaker (the remote's mute key). Blocks for the two wpctl calls; returns muted and the
/// volume it keeps.
pub fn speaker_mute_toggle() -> (bool, f32) {
    run(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
    let out = run(&["wpctl", "get-volume", "@DEFAULT_AUDIO_SINK@"]);
    let v = parse_wpctl_volume(&out.replace("[MUTED]", "")).unwrap_or(0.5);
    (out.contains("[MUTED]"), v)
}

/// Set the speaker volume; 0 also mutes it, anything above unmutes. Runs in the background; calls
/// in quick succession (volume keys held) are applied in order and only the newest pending value is
/// kept.
pub fn volume_set(frac: f32) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    static PENDING: Mutex<Option<f32>> = Mutex::new(None);
    static RUNNING: AtomicBool = AtomicBool::new(false);
    *PENDING.lock().unwrap() = Some(frac.clamp(0.0, 1.0));
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| loop {
        let next = PENDING.lock().unwrap().take();
        let Some(v) = next else {
            RUNNING.store(false, Ordering::SeqCst);
            // a value may have come in between take() and the store
            if PENDING.lock().unwrap().is_some() && !RUNNING.swap(true, Ordering::SeqCst) {
                continue;
            }
            return;
        };
        let sink = "@DEFAULT_AUDIO_SINK@";
        run(&["wpctl", "set-volume", "-l", "1.0", sink, &format!("{v:.3}")]);
        run(&["wpctl", "set-mute", sink, if v <= 0.0 { "1" } else { "0" }]);
    });
}

/// Pids whose /proc/<pid>/comm is `name` (first 15 bytes, like the kernel stores it).
pub fn pids_of(name: &str) -> Vec<u32> {
    let want = &name.as_bytes()[..name.len().min(15)];
    std::fs::read_dir("/proc")
        .map(|d| {
            d.flatten()
                .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
                .filter(|pid| {
                    std::fs::read(format!("/proc/{pid}/comm"))
                        .map(|c| c.trim_ascii_end() == want)
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// KEY_A, the first letter key: devices with it are keyboards (volume buttons and power keys are not).
const KEY_A: u32 = 30;

/// Does a /sys `capabilities/key` bitmask (space separated hex words, most significant first) have `bit`?
fn has_key_bit(mask: &str, bit: u32) -> bool {
    let words: Vec<u64> =
        mask.split_whitespace().rev().filter_map(|w| u64::from_str_radix(w, 16).ok()).collect();
    let (word, within) = ((bit / 64) as usize, bit % 64);
    words.get(word).is_some_and(|w| w >> within & 1 == 1)
}

/// A real keyboard (USB or Bluetooth) is connected: then the on-screen keyboard stays away.
pub fn physical_keyboard_present() -> bool {
    std::fs::read_dir("/sys/class/input")
        .map(|d| {
            d.flatten().any(|e| {
                let dir = e.path().join("device");
                e.file_name().to_string_lossy().starts_with("event")
                    && std::fs::read_to_string(dir.join("capabilities/key"))
                        .is_ok_and(|m| has_key_bit(&m, KEY_A))
            })
        })
        .unwrap_or(false)
}

/// KEY_UP: remotes (D-pad) and keyboards have it; the device's own buttons do not.
const KEY_UP: u32 = 103;

/// A remote or keyboard is connected (one with arrow keys or letters, other than the device's own buttons).
pub fn remote_or_keyboard_present() -> bool {
    let own = taunus_device::get().ok().and_then(|p| p.keys.device.clone());
    std::fs::read_dir("/sys/class/input")
        .map(|d| {
            d.flatten().any(|e| {
                let dir = e.path().join("device");
                let name = std::fs::read_to_string(dir.join("name")).unwrap_or_default();
                e.file_name().to_string_lossy().starts_with("event")
                    && own.as_deref() != Some(name.trim())
                    && std::fs::read_to_string(dir.join("capabilities/key"))
                        .is_ok_and(|m| has_key_bit(&m, KEY_UP) || has_key_bit(&m, KEY_A))
            })
        })
        .unwrap_or(false)
}

/// A mouse or touchpad is connected (relative X and Y axes; touch screens report absolute ones).
pub fn mouse_present() -> bool {
    std::fs::read_dir("/sys/class/input")
        .map(|d| {
            d.flatten().any(|e| {
                e.file_name().to_string_lossy().starts_with("event")
                    && std::fs::read_to_string(e.path().join("device/capabilities/rel"))
                        .is_ok_and(|m| is_mouse(&m))
            })
        })
        .unwrap_or(false)
}

/// REL_X and REL_Y in a `capabilities/rel` mask (a scroll wheel alone is no mouse).
fn is_mouse(rel: &str) -> bool {
    has_key_bit(rel, 0) && has_key_bit(rel, 1)
}

/// A `tdt control` session is driving this device (tdtd keeps this file with its pid while it does).
pub const REMOTE_CONTROL_FILE: &str = "/tmp/tdt-control.pid";

pub fn remote_control_active() -> bool {
    std::fs::read_to_string(REMOTE_CONTROL_FILE)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .is_some_and(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wpctl() {
        assert_eq!(parse_wpctl_volume("Volume: 0.35\n"), Some(0.35));
        assert_eq!(parse_wpctl_volume("Volume: 0.80 [MUTED]\n"), Some(0.0));
        assert_eq!(parse_wpctl_volume("Volume: 1.40"), Some(1.0));
        assert_eq!(parse_wpctl_volume("nothing"), None);
    }
    #[test]
    fn backlight_fake_sysfs() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path().join("panel");
        std::fs::create_dir(&b).unwrap();
        std::fs::write(b.join("max_brightness"), "200\n").unwrap();
        std::fs::write(b.join("brightness"), "50\n").unwrap();
        let bl = Backlight::at(d.path().to_str().unwrap());
        assert_eq!(bl.get(), 0.25);
        bl.set(0.5);
        assert_eq!(std::fs::read_to_string(b.join("brightness")).unwrap(), "100");
        assert_eq!(Backlight::at("/nonexistent").get(), 0.5);
        // by name (the profile's)
        std::fs::create_dir(d.path().join("a-first")).unwrap();
        assert!(Backlight::at(d.path().to_str().unwrap()).dir.unwrap().ends_with("a-first"));
        assert!(Backlight::named(d.path().to_str().unwrap(), Some("panel"))
            .dir
            .unwrap()
            .ends_with("panel"));
        assert!(Backlight::named(d.path().to_str().unwrap(), Some("other")).dir.is_none());
    }

    #[test]
    fn mouse_axes() {
        assert!(is_mouse("103"));
        assert!(!is_mouse("100")); // a wheel (REL_WHEEL) only
        assert!(!is_mouse("0"));
        assert!(!is_mouse(""));
    }

    #[test]
    fn keyboard_bit() {
        // 64-bit words: bit 30 is in the last word
        assert!(has_key_bit("ffff 0 0 ffffffff", KEY_A));
        assert!(!has_key_bit("100000 0 0 0", KEY_A));
        assert!(!has_key_bit("", KEY_A));
        // 32-bit words: bit 30 is in the last one too
        assert!(has_key_bit("1 0 40000000", KEY_A));
    }
}
