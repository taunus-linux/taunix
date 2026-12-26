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
    assert_eq!((p.title.as_str(), p.artist.as_str(), p.album.as_str()), ("Song", "Band", "Record"));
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
