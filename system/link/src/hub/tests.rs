use super::*;
use serde_json::json;
use std::time::Duration;
use taunus_companion_ipc::{ClientKind, FromLink, ToLink};
use taunus_companion_proto::{role, ToPhone};

mod flows;
mod harness;
mod noise;
mod setup;

use harness::{drain, env, valid, Env, Phone};

/// Every method, for every role and link: what the allow list does not name is refused and reaches
/// nobody.
#[test]
fn nothing_outside_the_role_gets_through() {
    for (role, link) in [
        (Role::None, Link::Bluetooth),
        (Role::None, Link::Wifi),
        (Role::Guest, Link::Bluetooth),
        (Role::Setup, Link::Bluetooth),
    ] {
        let mut e = env();
        e.state(true, role != Role::Setup);
        let mut p = e.connect(1, link);
        if role != Role::None {
            e.type_code(&mut p, None).unwrap();
            assert_eq!(e.hub.peers()[0].role, role);
        }
        drain(&mut e.shell);
        drain(&mut e.daemon);
        for method in role::methods().filter(|m| !role.may(m, link)) {
            let got = e.call(&mut p, method, valid(method));
            assert_eq!(
                got.map_err(|e| e.code),
                Err(taunus_companion_proto::Code::Forbidden),
                "{role:?} {link:?} {method}"
            );
        }
        let (shell, daemon) = e.requests();
        assert!(shell.is_empty() && daemon.is_empty(), "{role:?} {link:?}: {shell:?} {daemon:?}");
    }
}

#[test]
fn a_guest_drives_the_remote_and_the_shell_knows_it_is_a_guest() {
    let mut e = Env::claimed();
    let mut p = e.connect(1, Link::Bluetooth);
    assert!(matches!(p.drain()[0], ToPhone::Welcome { role: Role::None, .. }));
    e.type_code(&mut p, None).unwrap();
    assert!(e.call(&mut p, "remote.key", json!({"key": "down", "action": "down"})).is_ok());
    assert!(e.call(&mut p, "audio.get", json!({})).is_err(), "no reply yet: companiond answers");
    let (shell, daemon) = e.requests();
    assert_eq!((shell[0].m.as_str(), shell[0].role), ("remote.key", Role::Guest));
    assert_eq!((daemon[0].m.as_str(), daemon[0].role), ("audio.get", Role::Guest));
    // bad input never reaches the shell
    for (m, p_) in [
        ("remote.key", json!({"key": "power", "action": "down"})),
        ("remote.text", json!({"text": "x".repeat(5000)})),
        ("remote.pointer", json!({"dx": 1e9, "dy": 0})),
    ] {
        assert_eq!(
            e.call(&mut p, m, p_).map_err(|e| e.code),
            Err(taunus_companion_proto::Code::Invalid),
            "{m}"
        );
    }
    assert!(e.requests().0.is_empty());
    assert_eq!(
        e.call(&mut p, "fly", json!({})).map_err(|e| e.code),
        Err(taunus_companion_proto::Code::Unsupported)
    );
    // the code is remembered until linkd restarts, over Bluetooth only
    e.hub.disconnect(p.conn);
    assert!(matches!(drain(&mut e.shell).first(), Some(FromLink::Gone(_))));
    let mut again = e.connect(1, Link::Bluetooth);
    assert!(matches!(again.drain()[0], ToPhone::Welcome { role: Role::Guest, .. }));
    let mut wifi = e.connect(1, Link::Wifi);
    assert!(matches!(wifi.drain()[0], ToPhone::Welcome { role: Role::None, .. }));
}

#[test]
fn wrong_codes_run_out() {
    let mut e = Env::claimed();
    let mut p = e.connect(1, Link::Bluetooth);
    for _ in 0..3 {
        let got = e.type_code(&mut p, Some("abcdef")).unwrap_err();
        assert_eq!(got.reason.as_deref(), Some("wrong_code"));
    }
    assert!(
        matches!(drain(&mut e.shell).last(), Some(FromLink::Code(None))),
        "the card goes with the code"
    );
    let got = e.call(&mut p, "code.start", json!({})).unwrap_err();
    assert_eq!((got.code, got.wait.unwrap() >= 30), (taunus_companion_proto::Code::Rate, true));
    // a confirm without an exchange, and a second MAC for one exchange
    assert!(e.call(&mut p, "code.confirm", json!({"mac": ""})).is_err());
    assert!(e.hub.peers().is_empty());
}

/// A man in the middle has another TLS connection on each side: the right code still fails.
#[test]
fn another_tls_connection_fails() {
    let mut e = Env::claimed();
    let mut p = e.connect(1, Link::Bluetooth);
    p.exporter = [9; 32];
    assert_eq!(e.type_code(&mut p, None).unwrap_err().reason.as_deref(), Some("wrong_code"));
}

#[test]
fn no_passcode_no_guests() {
    let mut e = env();
    e.state(false, true);
    let mut p = e.connect(1, Link::Bluetooth);
    if !taunus_core::DEBUG_BUILD {
        let got = e.call(&mut p, "code.start", json!({})).unwrap_err();
        assert_eq!(got.reason.as_deref(), Some("no_passcode"));
        // and a passcode removed later throws the guests out
        e.state(true, true);
        e.type_code(&mut p, None).unwrap();
        e.state(false, true);
        assert!(p.closed() && e.hub.peers().is_empty());
    }
}

#[test]
fn the_card_goes_when_its_phone_does() {
    let mut e = Env::claimed();
    let mut p = e.connect(1, Link::Bluetooth);
    e.call(&mut p, "code.start", json!({})).unwrap();
    e.card();
    e.hub.disconnect(p.conn);
    assert!(drain(&mut e.shell).contains(&FromLink::Code(None)));
}

#[test]
fn only_so_many_strangers() {
    let mut e = Env::claimed();
    let _held: Vec<Phone> = (0..4).map(|n| e.connect(n, Link::Bluetooth)).collect();
    let (tx, _rx) = mpsc::channel(QUEUE);
    assert!(e
        .hub
        .connect(Fingerprint([9; 32]), "x", Link::Bluetooth, [0; 32], tx, false)
        .is_none());
    let mut own = e.companion(20, Link::Wifi);
    assert!(!own.closed(), "companions still get in");
}

#[test]
fn flooding_is_slowed() {
    let mut e = Env::claimed();
    let mut p = e.companion(1, Link::Wifi);
    let now = Instant::now();
    for i in 0..=310u32 {
        e.hub.request(p.conn, Some(i), "phones.list", json!({}), now);
        let got = p.drain();
        if i == 310 {
            assert!(matches!(
                &got[0],
                ToPhone::Reply { result: Err(x), .. }
                    if x.code == taunus_companion_proto::Code::Rate
            ));
        }
    }
}
