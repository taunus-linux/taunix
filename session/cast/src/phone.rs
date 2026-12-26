//! A phone playing here over Bluetooth, as BlueZ shows it: the A2DP transport (our sink endpoint), the device's
//! name and the phone's media player (AVRCP: track, position, status). Plain data, read from a snapshot.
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
pub type Objects = HashMap<String, HashMap<String, HashMap<String, Val>>>;

fn s<'a>(p: &'a HashMap<String, Val>, k: &str) -> &'a str {
    match p.get(k) {
        Some(Val::Str(v)) => v,
        _ => "",
    }
}
fn i(p: &HashMap<String, Val>, k: &str) -> Option<i64> {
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

/// The A2DP codec of a transport: `Codec` and, for vendor codecs (0xff), the vendor and codec ids that open
/// `Configuration`.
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

/// The phone playing here, if one is connected: the first transport from a phone (sorted by path), its device
/// and that device's player (one that plays first).
pub fn find(o: &Objects) -> Option<Phone> {
    let mut transports: Vec<_> = o
        .iter()
        .filter_map(|(p, ifs)| Some((p, ifs.get(TRANSPORT)?)))
        .filter(|(_, t)| s(t, "UUID") == A2DP_SINK)
        .collect();
    transports.sort_by(|a, b| a.0.cmp(b.0));
    let (path, t) = transports.into_iter().next()?;
    let dev_path = s(t, "Device");
    let dev = o.get(dev_path).and_then(|ifs| ifs.get(DEVICE));
    let device = dev
        .map(|d| if s(d, "Alias").is_empty() { s(d, "Name") } else { s(d, "Alias") })
        .unwrap_or("")
        .to_string();
    let config = match t.get("Configuration") {
        Some(Val::Bytes(b)) => b.as_slice(),
        _ => &[],
    };
    let mut players: Vec<_> = o
        .iter()
        .filter_map(|(p, ifs)| Some((p, ifs.get(PLAYER)?)))
        .filter(|(_, pl)| s(pl, "Device") == dev_path)
        .collect();
    players.sort_by(|a, b| {
        (s(b.1, "Status") == "playing").cmp(&(s(a.1, "Status") == "playing")).then(a.0.cmp(b.0))
    });
    let mut phone = Phone {
        transport: path.clone(),
        volume: i(t, "Volume").map(|v| v.clamp(0, 127) as u16),
        codec: codec(i(t, "Codec").unwrap_or(-1), config),
        device,
        address: dev.map(|d| s(d, "Address").to_string()).unwrap_or_default(),
        // without a player, the stream says whether it plays
        status: if s(t, "State") == "active" { "playing" } else { "paused" }.into(),
        ..Default::default()
    };
    if let Some((pp, pl)) = players.into_iter().next() {
        phone.player = Some(pp.clone());
        if !s(pl, "Status").is_empty() {
            phone.status = match s(pl, "Status") {
                "playing" | "forward-seek" | "reverse-seek" => "playing",
                "paused" => "paused",
                _ => "stopped",
            }
            .into();
        }
        phone.position_ms = i(pl, "Position").unwrap_or(0).max(0) as u64;
        phone.obex_port = i(pl, "ObexPort").and_then(|v| u16::try_from(v).ok()).filter(|&v| v > 0);
        if let Some(Val::Dict(track)) = pl.get("Track") {
            phone.title = s(track, "Title").to_string();
            phone.artist = s(track, "Artist").to_string();
            phone.album = s(track, "Album").to_string();
            phone.duration_ms = i(track, "Duration").unwrap_or(0).max(0) as u64;
            phone.img_handle = s(track, "ImgHandle").to_string();
        }
    }
    Some(phone)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(kv: &[(&str, Val)]) -> HashMap<String, Val> {
        kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }
    fn st(v: &str) -> Val {
        Val::Str(v.into())
    }

    fn objects(player: bool) -> Objects {
        let dev = "/org/bluez/hci0/dev_AA";
        let mut o = Objects::new();
        o.entry(dev.into()).or_default().insert(
            DEVICE.into(),
            props(&[
                ("Alias", st("Ada's phone")),
                ("Address", st("AA:BB:CC:DD:EE:FF")),
                ("Connected", Val::Bool(true)),
            ]),
        );
        o.entry(format!("{dev}/sep1/fd0")).or_default().insert(
            TRANSPORT.into(),
            props(&[
                ("UUID", st(A2DP_SINK)),
                ("Device", st(dev)),
                ("State", st("active")),
                ("Volume", Val::Int(64)),
                ("Codec", Val::Int(2)),
            ]),
        );
        // headphones (the device sends): not a phone
        o.entry("/org/bluez/hci0/dev_BB/sep1/fd1".into()).or_default().insert(
            TRANSPORT.into(),
            props(&[
                ("UUID", st("0000110a-0000-1000-8000-00805f9b34fb")),
                ("Device", st("/org/bluez/hci0/dev_BB")),
            ]),
        );
        if player {
            let track = props(&[
                ("Title", st("Song")),
                ("Artist", st("Band")),
                ("Album", st("Record")),
                ("Duration", Val::Int(200_000)),
                ("ImgHandle", st("1000001")),
            ]);
            o.entry(format!("{dev}/avrcp/player0")).or_default().insert(
                PLAYER.into(),
                props(&[
                    ("Device", st(dev)),
                    ("Status", st("paused")),
                    ("Position", Val::Int(42_000)),
                    ("ObexPort", Val::Int(0x1021)),
                    ("Track", Val::Dict(track)),
                ]),
            );
        }
        o
    }

    #[test]
    fn a_phone_with_its_player() {
        let p = find(&objects(true)).unwrap();
        assert_eq!(p.device, "Ada's phone");
        assert_eq!(
            (p.title.as_str(), p.artist.as_str(), p.album.as_str()),
            ("Song", "Band", "Record")
        );
        assert_eq!((p.duration_ms, p.position_ms), (200_000, 42_000));
        assert_eq!(p.status, "paused", "the player's status wins over the stream's");
        assert_eq!((p.volume, p.codec.as_str()), (Some(64), "AAC"));
        assert_eq!(
            (p.address.as_str(), p.obex_port, p.img_handle.as_str()),
            ("AA:BB:CC:DD:EE:FF", Some(0x1021), "1000001")
        );
        assert!(p.player.unwrap().ends_with("player0"));
    }

    #[test]
    fn without_a_player_the_stream_tells() {
        let p = find(&objects(false)).unwrap();
        assert!(p.playing() && p.player.is_none() && p.title.is_empty());
    }

    #[test]
    fn headphones_alone_are_no_phone() {
        let mut o = objects(true);
        o.retain(|p, _| p.contains("dev_BB"));
        assert!(find(&o).is_none());
    }

    #[test]
    fn codecs() {
        assert_eq!(codec(0, &[]), "SBC");
        assert_eq!(codec(0xff, &[0x2d, 0x01, 0, 0, 0xaa, 0x00, 0x07]), "LDAC");
        assert_eq!(codec(0xff, &[0x4f, 0, 0, 0, 0x01, 0]), "aptX");
    }
}
