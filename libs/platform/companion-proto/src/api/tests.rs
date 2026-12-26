use super::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

fn round<T: DeserializeOwned + Serialize + PartialEq + std::fmt::Debug>(v: Value) -> T {
    let t: T = serde_json::from_value(v.clone()).unwrap();
    let back: T = serde_json::from_value(serde_json::to_value(&t).unwrap()).unwrap();
    assert_eq!(t, back);
    t
}

#[test]
fn params_round_trip() {
    let k: KeyPress = round(json!({"key": "play_pause", "action": "down"}));
    assert_eq!(k.key, Key::PlayPause);
    assert_eq!(round::<Edit>(json!({"enter": true})), Edit { delete: 0, enter: true });
    round::<Motion>(json!({"dx": 1.5, "dy": -3}));
    round::<RoleInfo>(json!({"role": "companion", "id": "ab", "seed": 9223372036854775808u64,
            "addresses": ["10.0.0.2"], "port": 5790}));
    round::<WifiState>(
        json!({"available": true, "powered": true, "scanning": false, "connected": null,
            "networks": [{"ssid": "x", "security": "psk", "dbm": -40}]}),
    );
    round::<BtAction>(json!({"id": "x", "action": "forget"}));
    assert_eq!(round::<OpenFlow>(json!({"flow": "factory_reset"})).flow, Flow::FactoryReset);
    assert_eq!(round::<OpenFlow>(json!({"flow": "aod_no_lock"})).flow, Flow::AodNoLock);
    // a setting of a newer device is still listed
    let s: SettingInfo =
        round(json!({"name": "x", "type": "colour", "available": true, "value": "#fff"}));
    assert_eq!((s.kind, s.tier), (Kind::Text, Tier::D));
    round::<Accounts>(json!({"accounts": [{"id": 1, "kind": "claude"}]}));
    round::<Listing>(
        json!({"entries": [{"name": "a", "dir": false, "size": 1, "mtime": 2}], "next": 500}),
    );
}
