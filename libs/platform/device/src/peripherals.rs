//! Internal storage, the USB gadget and the sound card.
use serde::Deserialize;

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
