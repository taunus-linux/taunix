//! The screen and its touch controller.
use serde::Deserialize;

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
