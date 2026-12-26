use super::*;

type Entry<'a> = (&'a str, &'a str, &'a [(&'a str, Prop)]);

fn obj(entries: &[Entry]) -> Objects {
    let mut o = Objects::new();
    for (path, iface, ps) in entries {
        o.entry(path.to_string()).or_default().insert(
            iface.to_string(),
            ps.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        );
    }
    o
}

#[test]
fn wifi() {
    let s = |v: &str| Prop::Str(v.into());
    let o = obj(&[
        ("/net/connman/iwd/0/4", "net.connman.iwd.Device", &[("Powered", Prop::Bool(true))]),
        (
            "/net/connman/iwd/0/4",
            "net.connman.iwd.Station",
            &[
                ("State", s("connected")),
                ("ConnectedNetwork", s("/n/home")),
                ("Scanning", Prop::Bool(false)),
            ],
        ),
        (
            "/n/home",
            "net.connman.iwd.Network",
            &[
                ("Name", s("Home")),
                ("Type", s("psk")),
                ("Connected", Prop::Bool(true)),
                ("KnownNetwork", s("/k/1")),
            ],
        ),
        ("/n/cafe", "net.connman.iwd.Network", &[("Name", s("Cafe")), ("Type", s("open"))]),
    ]);
    let w = wifi_state(
        &o,
        &[("/n/home".into(), -4500), ("/n/cafe".into(), -7800), ("/n/gone".into(), -9000)],
    );
    assert!(w.available && w.powered && !w.scanning);
    assert_eq!(w.connected.as_deref(), Some("Home"));
    assert_eq!(w.networks.len(), 3);
    assert_eq!(
        (w.networks[0].known, w.networks[0].connected, w.networks[0].dbm),
        (true, true, -45.0)
    );
    assert_eq!(
        (w.networks[1].name.as_str(), w.networks[1].kind.as_str(), w.networks[1].known),
        ("Cafe", "open", false)
    );
    assert_eq!(w.networks[2].name, "?");
    assert_eq!((w.networks[0].status, w.networks[1].status), (Some(Status::Connected), None));
    assert_eq!(wifi_state(&Objects::new(), &[]), Wifi::default());
    // while joining, iwd already calls the network connected: it is not
    let mut o = o;
    o.get_mut("/net/connman/iwd/0/4")
        .unwrap()
        .get_mut("net.connman.iwd.Station")
        .unwrap()
        .insert("State".into(), s("connecting"));
    let w = wifi_state(&o, &[("/n/home".into(), -4500)]);
    assert!(w.connecting && w.connected.is_none() && !w.networks[0].connected);
    assert_eq!(w.networks[0].status, Some(Status::Connecting));
}

#[test]
fn bluetooth() {
    let s = |v: &str| Prop::Str(v.into());
    let o = obj(&[
        (
            "/org/bluez/hci0",
            "org.bluez.Adapter1",
            &[("Powered", Prop::Bool(true)), ("Discovering", Prop::Bool(true))],
        ),
        ("/org/bluez/hci0/a", "org.bluez.Device1", &[("Name", s("Zed")), ("RSSI", Prop::Int(-40))]),
        (
            "/org/bluez/hci0/b",
            "org.bluez.Device1",
            &[("Name", s("Alpha")), ("RSSI", Prop::Int(-70))],
        ),
        (
            "/org/bluez/hci0/c",
            "org.bluez.Device1",
            &[
                ("Alias", s("Headset")),
                ("Name", s("WH-1000")),
                ("Paired", Prop::Bool(true)),
                ("Icon", s("audio-headset")),
            ],
        ),
        (
            "/org/bluez/hci0/d",
            "org.bluez.Device1",
            &[
                ("Address", s("AA:BB")),
                ("Paired", Prop::Bool(true)),
                ("Connected", Prop::Bool(true)),
            ],
        ),
        // nameless and unpaired: hidden
        ("/org/bluez/hci0/e", "org.bluez.Device1", &[("Address", s("CC:DD"))]),
    ]);
    let b = bt_state(&o, &["/org/bluez/hci0/a".to_string()]);
    assert!(b.available && b.powered && b.discovering);
    let names: Vec<_> = b.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["AA:BB", "Headset", "Zed", "Alpha"]);
    assert_eq!(b.connected_name(), Some("AA:BB"));
    assert_eq!(b.devices[1].icon, "audio-headset");
    assert_eq!(b.devices[3].icon, "bluetooth");
    assert!(b.devices[2].busy && !b.devices[3].busy);
}
