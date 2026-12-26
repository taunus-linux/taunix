//! The device profile: every fact about the hardware the apps and services use (display, keys, storage, USB,
//! audio, camera). One TOML file per device (devices/<id>/device.toml in the source tree), shipped in the image as
//! /usr/share/taunus/device.toml; nothing else in the programs is specific to a device.
//!
//! `get()` reads it once per process. `$TAUNUS_DEVICE_PROFILE` points elsewhere (PC previews, tests).
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

mod form;
pub use form::FormFactor;

/// Where the image has the profile.
pub const PATH: &str = "/usr/share/taunus/device.toml";
/// Overrides PATH.
pub const ENV: &str = "TAUNUS_DEVICE_PROFILE";

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// short name (hostname, USB serial fallback)
    pub id: String,
    /// what the user sees ("Echo Show 8 (2nd gen)")
    pub name: String,
    /// "tab" (touch screen, held or close) or "tv" (remote, seen from afar); tab when unset
    #[serde(default)]
    pub form_factor: FormFactor,
    pub display: Display,
    pub touch: Option<Touch>,
    #[serde(default)]
    pub keys: Keys,
    pub storage: Storage,
    pub usb: Usb,
    pub audio: Option<Audio>,
    #[serde(default)]
    pub camera: Camera,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    /// DRM connector name as the compositor reports it ("DSI-1")
    pub output: String,
    /// wl_output transform in degrees: 0, 90, 180 or 270
    #[serde(default)]
    pub rotation: u16,
    /// /sys/class/backlight/<name>; the first one there when unset
    pub backlight: Option<String>,
    /// experimental: set when the device can change its refresh rate
    pub refresh: Option<Refresh>,
}

/// A file with the refresh rate in Hz: anyone reads it, root (taunus-hwd) writes it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    pub control: String,
    /// the range it takes; max is the panel's normal rate
    pub min: u32,
    pub max: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Touch {
    pub name: String,
    /// libinput calibration matrix (its udev rule sets it)
    pub calibration: Option<[f32; 6]>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keys {
    /// input device name of the buttons and switches
    pub device: Option<String>,
    pub volume_up: Option<Code>,
    pub volume_down: Option<Code>,
    /// side/power button: toggles screen off/on
    pub power: Option<Code>,
    /// input devices whose events nobody may see: taunus-hwd takes them and drops everything
    #[serde(default)]
    pub ignore: Vec<String>,
    /// switch: 1 = microphone and camera off
    pub mute_switch: Option<Code>,
    /// switch: 1 = camera covered
    pub camera_cover: Option<Code>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    /// block device of the internal storage ("mmcblk0")
    pub disk: String,
    /// GPT partition names
    pub system: String,
    pub boot: String,
    pub userdata: String,
    /// ext4 labels
    pub root_label: String,
    pub data_label: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usb {
    pub manufacturer: String,
    pub product: String,
    /// kernel command line key with the serial number
    pub serial_cmdline: Option<String>,
    /// USB configfs network function: "ncm" (default) or "rndis"
    pub net_function: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audio {
    /// ALSA card id
    pub card: String,
    /// simple mixer control of the speaker volume
    pub volume_control: Option<String>,
    /// percent the volume starts at when the driver left it at 0
    pub initial_volume: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    /// i2c drivers of the camera sensors (runtime PM "active" = streaming)
    #[serde(default)]
    pub sensor_drivers: Vec<String>,
    /// the viewfinder (taunus-camera); None = no camera apps can use
    pub capture: Option<Capture>,
}

/// A raw Bayer capture path without ISP: sensor → receiver → video node. taunus-camera sets every pad to the
/// sensor's mode, captures 10-bit packed Bayer and does demosaicing, white balance and exposure itself.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    /// name of the video node (/sys/class/video4linux/video*/name)
    pub video: String,
    /// sub-device pads from the sensor on, "<entity name>:<pad>"; the first one is the sensor (exposure, gain)
    pub pads: Vec<String>,
    pub width: u32,
    pub height: u32,
    /// colour order of the top-left 2x2: "BGGR", "RGGB", "GBRG" or "GRBG"
    pub bayer: String,
    /// how 10-bit samples are packed: "mipi" (CSI-2 RAW10, what V4L2 says) or "lsb" (one little-endian bit stream)
    #[serde(default = "mipi")]
    pub packing: String,
    /// the sensor's black level in 10-bit units
    #[serde(default = "black_level")]
    pub black_level: u16,
    /// clockwise turn that makes the picture upright on the screen: 0, 90, 180 or 270
    #[serde(default)]
    pub rotation: u16,
    /// the camera faces the user: the picture is shown mirrored
    #[serde(default)]
    pub front: bool,
}

fn mipi() -> String {
    "mipi".into()
}

fn black_level() -> u16 {
    64
}

/// An input event code (KEY_*, SW_*), written as its name or as a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Code(pub u16);

/// Names the profiles may use (linux/input-event-codes.h).
const CODES: &[(&str, u16)] = &[
    ("KEY_MUTE", 113),
    ("KEY_VOLUMEDOWN", 114),
    ("KEY_VOLUMEUP", 115),
    ("KEY_POWER", 116),
    ("KEY_MICMUTE", 248),
    ("KEY_CAMERA", 212),
    ("SW_LID", 0x00),
    ("SW_TABLET_MODE", 0x01),
    ("SW_HEADPHONE_INSERT", 0x02),
    ("SW_RFKILL_ALL", 0x03),
    ("SW_MICROPHONE_INSERT", 0x04),
    ("SW_DOCK", 0x05),
    ("SW_CAMERA_LENS_COVER", 0x09),
    ("SW_MUTE_DEVICE", 0x0e),
];

impl Code {
    pub fn named(name: &str) -> Option<Code> {
        CODES.iter().find(|(n, _)| *n == name).map(|(_, c)| Code(*c))
    }
}

impl<'de> Deserialize<'de> for Code {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Code, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Num(u16),
            Name(String),
        }
        match Raw::deserialize(d)? {
            Raw::Num(n) => Ok(Code(n)),
            Raw::Name(s) => Code::named(&s)
                .ok_or_else(|| serde::de::Error::custom(format!("unknown input event code {s:?}"))),
        }
    }
}

impl Usb {
    /// The serial number from a kernel command line, if the profile names its key and it is there.
    pub fn serial(&self, cmdline: &str) -> Option<String> {
        let key = self.serial_cmdline.as_deref()?;
        cmdline
            .split_whitespace()
            .find_map(|w| w.strip_prefix(key)?.strip_prefix('='))
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    }
}

/// Why there is no profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Profile {
    /// Parse and check a profile.
    pub fn parse(text: &str) -> Result<Profile, String> {
        let p: Profile = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_string())?;
        if !matches!(p.display.rotation, 0 | 90 | 180 | 270) {
            return Err(format!(
                "display.rotation must be 0, 90, 180 or 270, not {}",
                p.display.rotation
            ));
        }
        if p.display.refresh.as_ref().is_some_and(|r| r.min == 0 || r.min >= r.max) {
            return Err("display.refresh: 0 < min < max".into());
        }
        if p.id.is_empty()
            || !p.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!("id {:?}: lower case letters, digits and '-' only", p.id));
        }
        if p.audio.as_ref().and_then(|a| a.initial_volume).is_some_and(|v| v > 100) {
            return Err("audio.initial_volume is a percentage (0..100)".into());
        }
        Ok(p)
    }

    pub fn load(path: &Path) -> Result<Profile, Error> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            Error(if e.kind() == std::io::ErrorKind::NotFound {
                format!("device profile {} is missing: the image has to ship devices/<DEVICE>/device.toml there", path.display())
            } else {
                format!("device profile {}: {e}", path.display())
            })
        })?;
        Profile::parse(&text).map_err(|e| Error(format!("device profile {}: {e}", path.display())))
    }
}

/// The profile's path: $TAUNUS_DEVICE_PROFILE or PATH.
pub fn path() -> PathBuf {
    std::env::var_os(ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PATH.into())
}

/// This device's profile, read once.
pub fn get() -> Result<&'static Profile, &'static Error> {
    static P: OnceLock<Result<Profile, Error>> = OnceLock::new();
    P.get_or_init(|| Profile::load(&path())).as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: &str = r#"
        id = "dev"
        name = "Some Device"
        [display]
        output = "HDMI-A-1"
        [storage]
        disk = "sda"
        system = "root"
        boot = "boot"
        userdata = "home"
        root_label = "dev-root"
        data_label = "dev-data"
        [usb]
        manufacturer = "M"
        product = "P"
    "#;

    #[test]
    fn form_factor_is_tab_or_tv() {
        let tv = MIN.replacen("[display]", "form_factor = \"tv\"\n        [display]", 1);
        assert_eq!(Profile::parse(&tv).unwrap().form_factor, FormFactor::Tv);
        let phone = MIN.replacen("[display]", "form_factor = \"phone\"\n        [display]", 1);
        assert!(Profile::parse(&phone).is_err());
    }

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    #[test]
    fn minimal_profile_has_defaults() {
        let p = Profile::parse(MIN).unwrap();
        assert_eq!(p.display.rotation, 0);
        assert_eq!(p.form_factor, FormFactor::Tab);
        assert_eq!(p.display.backlight, None);
        assert_eq!(p.keys, Keys::default());
        assert!(p.touch.is_none() && p.audio.is_none() && p.camera.sensor_drivers.is_empty());
        assert_eq!(p.usb.serial("androidboot.serialno=X"), None);
    }

    #[test]
    fn athena() {
        let p = Profile::load(&repo().join("devices/athena/device.toml")).unwrap();
        assert_eq!(p.id, "athena");
        assert_eq!(p.name, "Echo Show 8 (2nd gen)");
        assert_eq!(p.form_factor, FormFactor::Tab);
        assert_eq!((p.display.output.as_str(), p.display.rotation), ("DSI-1", 270));
        assert_eq!(p.display.refresh, None);
        assert_eq!(p.keys.device.as_deref(), Some("gpio-keys"));
        assert_eq!((p.keys.volume_up, p.keys.volume_down), (Some(Code(115)), Some(Code(114))));
        assert_eq!((p.keys.mute_switch, p.keys.camera_cover), (Some(Code(14)), Some(Code(9))));
        assert_eq!(
            (p.keys.power, p.keys.ignore.as_slice()),
            (None, ["mtk-pmic-keys".to_string()].as_slice())
        );
        assert_eq!(
            (p.storage.system.as_str(), p.storage.boot.as_str(), p.storage.userdata.as_str()),
            ("system", "boot", "userdata")
        );
        assert_eq!(p.storage.data_label, "athena-data");
        assert_eq!(p.usb.serial("ro androidboot.serialno=G0123 quiet").as_deref(), Some("G0123"));
        assert_eq!(p.usb.serial("ro androidboot.serialno= quiet"), None);
        assert_eq!(p.audio.as_ref().unwrap().initial_volume, Some(35));
        assert_eq!(p.camera.sensor_drivers, ["ov13855"]);
        let c = p.camera.capture.as_ref().unwrap();
        assert_eq!(
            (c.video.as_str(), c.width, c.height, c.bayer.as_str(), c.black_level, c.front),
            ("1a050510.camsv video stream", 2112, 1568, "BGGR", 64, true)
        );
        assert_eq!(c.packing, "lsb");
        assert_eq!(c.pads.first().map(String::as_str), Some("ov13855 2-0036:0"));
    }

    #[test]
    fn every_device_profile_parses_and_matches_its_overlay() {
        let dir = repo().join("devices");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = Profile::load(&e.path().join("device.toml")).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(p.id, e.file_name().to_string_lossy(), "id = the directory name");
            // the touch rule in the overlay sets what the profile says
            if let Some(t) = &p.touch {
                let rules = std::fs::read_dir(e.path().join("overlay/etc/udev/rules.d"))
                    .map(|d| {
                        d.flatten()
                            .filter_map(|f| std::fs::read_to_string(f.path()).ok())
                            .collect::<String>()
                    })
                    .unwrap_or_default();
                assert!(
                    rules.contains(&format!("ATTRS{{name}}==\"{}\"", t.name)),
                    "{}: no udev rule for {}",
                    p.id,
                    t.name
                );
                if let Some(m) = t.calibration {
                    let m: Vec<String> = m.iter().map(|v| v.to_string()).collect();
                    assert!(
                        rules.contains(&format!(
                            "LIBINPUT_CALIBRATION_MATRIX}}=\"{}\"",
                            m.join(" ")
                        )),
                        "{}: calibration",
                        p.id
                    );
                }
            }
            // the root label in the overlay's fstab
            if let Ok(fstab) = std::fs::read_to_string(e.path().join("overlay/etc/fstab")) {
                assert!(
                    fstab.contains(&format!("LABEL={} ", p.storage.root_label)),
                    "{}: fstab",
                    p.id
                );
            }
            n += 1;
        }
        assert!(n > 0);
    }

    /// A device overlay that replaces a generic file keeps everything of it (only adds its own lines).
    #[test]
    fn device_overlays_extend_the_generic_files() {
        fn files(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    files(&e.path(), out)
                } else {
                    out.push(e.path())
                }
            }
        }
        let mut n = 0;
        for d in std::fs::read_dir(repo().join("devices")).unwrap().flatten() {
            let ov = d.path().join("overlay");
            let mut v = Vec::new();
            files(&ov, &mut v);
            for f in v {
                let generic = repo().join("image/rootfs").join(f.strip_prefix(&ov).unwrap());
                let Ok(g) = std::fs::read_to_string(&generic) else { continue };
                let mine = std::fs::read_to_string(&f).unwrap();
                let code = |l: &&str| {
                    !l.trim().is_empty()
                        && !l.trim_start().starts_with('#')
                        && !l.trim_start().starts_with("<!--")
                };
                for l in g.lines().filter(code) {
                    assert!(
                        mine.lines().any(|m| m == l),
                        "{} lacks {:?} of {}",
                        f.display(),
                        l,
                        generic.display()
                    );
                }
                n += 1;
            }
        }
        assert!(n > 0);
    }

    #[test]
    fn mistakes_are_errors() {
        assert!(Profile::parse(&MIN.replace("[display]", "[display]\nrotation = 45"))
            .unwrap_err()
            .contains("rotation"));
        assert!(Profile::parse(&MIN.replace("[usb]", "[keys]\nvolume_up = \"KEY_NOPE\"\n[usb]"))
            .unwrap_err()
            .contains("KEY_NOPE"));
        // a typo is not silently ignored
        assert!(Profile::parse(&MIN.replace("[display]", "[display]\nrotaton = 90")).is_err());
        assert!(Profile::parse(&MIN.replace("id = \"dev\"", "id = \"Dev 1\"")).is_err());
        assert!(Profile::parse("id = \"x\"").is_err());
        let refresh = |min| {
            MIN.replace(
                "[storage]",
                &format!("[display.refresh]\ncontrol = \"/x\"\nmin = {min}\nmax = 60\n[storage]"),
            )
        };
        assert_eq!(
            Profile::parse(&refresh(1)).unwrap().display.refresh.map(|r| (r.min, r.max)),
            Some((1, 60))
        );
        assert!(Profile::parse(&refresh(60)).unwrap_err().contains("refresh"));
        assert_eq!(
            Profile::parse(&MIN.replace("[usb]", "[keys]\nvolume_up = 7\n[usb]"))
                .unwrap()
                .keys
                .volume_up,
            Some(Code(7))
        );
    }

    #[test]
    fn missing_profile_says_so() {
        let e = Profile::load(Path::new("/nonexistent/device.toml")).unwrap_err();
        assert!(e.to_string().contains("/nonexistent/device.toml is missing"), "{e}");
    }
}
