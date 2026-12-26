//! The camera sensors and the raw capture path behind the viewfinder.
use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    /// i2c drivers of the camera sensors (runtime PM "active" = streaming)
    #[serde(default)]
    pub sensor_drivers: Vec<String>,
    /// the viewfinder (taunus-camera); None = no camera apps can use
    pub capture: Option<Capture>,
}

/// A raw Bayer capture path without ISP: sensor → receiver → video node. taunus-camera sets every
/// pad to the sensor's mode, captures 10-bit packed Bayer and does demosaicing, white balance and
/// exposure itself.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    /// name of the video node (/sys/class/video4linux/video*/name)
    pub video: String,
    /// sub-device pads from the sensor on, "<entity name>:<pad>"; the first one is the sensor
    /// (exposure, gain)
    pub pads: Vec<String>,
    pub width: u32,
    pub height: u32,
    /// colour order of the top-left 2x2: "BGGR", "RGGB", "GBRG" or "GRBG"
    pub bayer: String,
    /// how 10-bit samples are packed: "mipi" (CSI-2 RAW10, what V4L2 says) or "lsb" (one
    /// little-endian bit stream)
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
