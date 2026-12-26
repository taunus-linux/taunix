//! A phone playing here over Bluetooth, as BlueZ shows it: the A2DP transport (our sink endpoint),
//! the device's name and the phone's media player (AVRCP: track, position, status). Plain data,
//! read from a snapshot.
use std::collections::HashMap;

/// Our endpoint's UUID on a transport from a phone (A2DP sink: the device receives).
pub const A2DP_SINK: &str = "0000110b-0000-1000-8000-00805f9b34fb";
pub const TRANSPORT: &str = "org.bluez.MediaTransport1";
pub const PLAYER: &str = "org.bluez.MediaPlayer1";
pub const DEVICE: &str = "org.bluez.Device1";

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Bool(bool),
    Str(String),
    Int(i64),
    Bytes(Vec<u8>),
    Dict(HashMap<String, Val>),
    Other,
}

/// path -> interface -> property -> value
pub type Objects = HashMap<String, HashMap<String, Props>>;
/// property -> value
pub type Props = HashMap<String, Val>;

fn text<'a>(p: &'a Props, k: &str) -> &'a str {
    match p.get(k) {
        Some(Val::Str(v)) => v,
        _ => "",
    }
}
fn int(p: &Props, k: &str) -> Option<i64> {
    match p.get(k) {
        Some(Val::Int(v)) => Some(*v),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phone {
    pub transport: String,
    /// AVRCP absolute volume, 0..127 (None until the phone uses it)
    pub volume: Option<u16>,
    /// "SBC", "AAC", "LDAC", …
    pub codec: String,
    pub device: String,
    /// the phone's Bluetooth address (for the cover art session)
    pub address: String,
    /// the media player, for the controls
    pub player: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    /// "playing" | "paused" | "stopped"
    pub status: String,
    /// the phone offers cover art (AVRCP 1.6, BIP over OBEX) on this L2CAP PSM
    pub obex_port: Option<u16>,
    /// the cover of this track on the phone (only while our OBEX session is open)
    pub img_handle: String,
    /// the cover, fetched (cover.rs): a file, "" none
    pub art: String,
}

impl Phone {
    pub fn playing(&self) -> bool {
        self.status == "playing"
    }

    /// What the shell gets (volume is sent apart, as the speaker's level).
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "device": self.device,
            "title": self.title,
            "artist": self.artist,
            "album": self.album,
            "duration": self.duration_ms,
            "position": self.position_ms,
            "status": self.status,
            "controls": self.player.is_some(),
            "art": self.art,
        })
    }
}

/// The A2DP codec of a transport: `Codec` and, for vendor codecs (0xff), the vendor and codec ids
/// that open `Configuration`.
pub fn codec(id: i64, config: &[u8]) -> String {
    match id {
        0 => "SBC".into(),
        2 => "AAC".into(),
        0xff if config.len() >= 6 => {
            let vendor = u32::from_le_bytes([config[0], config[1], config[2], config[3]]);
            let codec = u16::from_le_bytes([config[4], config[5]]);
            match (vendor, codec) {
                (0x012d, 0x00aa) => "LDAC".into(),
                (0x004f, 0x0001) => "aptX".into(),
                (0x00d7, 0x0024) => "aptX HD".into(),
                _ => format!("vendor {vendor:04x}:{codec:04x}"),
            }
        }
        other => format!("codec {other}"),
    }
}

/// Every object with `interface`, sorted by path.
fn with_interface<'a>(o: &'a Objects, interface: &str) -> Vec<(&'a String, &'a Props)> {
    let mut found: Vec<_> =
        o.iter().filter_map(|(p, ifs)| Some((p, ifs.get(interface)?))).collect();
    found.sort_by(|a, b| a.0.cmp(b.0));
    found
}

/// The phone playing here, if one is connected: the first transport from a phone (sorted by path),
/// its device and that device's player (one that plays first).
pub fn find(o: &Objects) -> Option<Phone> {
    let (path, t) =
        with_interface(o, TRANSPORT).into_iter().find(|(_, t)| text(t, "UUID") == A2DP_SINK)?;
    let dev_path = text(t, "Device");
    let dev = o.get(dev_path).and_then(|ifs| ifs.get(DEVICE));
    let device = dev
        .map(|d| if text(d, "Alias").is_empty() { text(d, "Name") } else { text(d, "Alias") })
        .unwrap_or("")
        .to_string();
    let config = match t.get("Configuration") {
        Some(Val::Bytes(b)) => b.as_slice(),
        _ => &[],
    };
    let mut phone = Phone {
        transport: path.clone(),
        volume: int(t, "Volume").map(|v| v.clamp(0, 127) as u16),
        codec: codec(int(t, "Codec").unwrap_or(-1), config),
        device,
        address: dev.map(|d| text(d, "Address").to_string()).unwrap_or_default(),
        // without a player, the stream says whether it plays
        status: if text(t, "State") == "active" { "playing" } else { "paused" }.into(),
        ..Default::default()
    };
    let mut players = with_interface(o, PLAYER);
    players.retain(|(_, pl)| text(pl, "Device") == dev_path);
    // stable: among equals the first path stays first
    players.sort_by_key(|(_, pl)| text(pl, "Status") != "playing");
    if let Some((path, player)) = players.first() {
        phone.player = Some((*path).clone());
        read_player(&mut phone, player);
    }
    Some(phone)
}

/// Status, position, cover port and track from the media player.
fn read_player(phone: &mut Phone, player: &Props) {
    let status = text(player, "Status");
    if !status.is_empty() {
        phone.status = match status {
            "playing" | "forward-seek" | "reverse-seek" => "playing",
            "paused" => "paused",
            _ => "stopped",
        }
        .into();
    }
    phone.position_ms = int(player, "Position").unwrap_or(0).max(0) as u64;
    phone.obex_port =
        int(player, "ObexPort").and_then(|v| u16::try_from(v).ok()).filter(|&v| v > 0);
    if let Some(Val::Dict(track)) = player.get("Track") {
        phone.title = text(track, "Title").to_string();
        phone.artist = text(track, "Artist").to_string();
        phone.album = text(track, "Album").to_string();
        phone.duration_ms = int(track, "Duration").unwrap_or(0).max(0) as u64;
        phone.img_handle = text(track, "ImgHandle").to_string();
    }
}

#[cfg(test)]
mod tests;
