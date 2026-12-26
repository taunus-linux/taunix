//! Setup, pairing, removal.
use super::*;

fn pair_card(e: &mut Env) -> taunus_companion_ipc::PairCard {
    drain(&mut e.shell)
        .into_iter()
        .find_map(|m| match m {
            FromLink::Pair(Some(c)) => Some(c),
            _ => None,
        })
        .expect("a pairing card")
}

fn guest(e: &mut Env) -> Phone {
    let mut p = e.connect(1, Link::Bluetooth);
    e.type_code(&mut p, None).unwrap();
    drain(&mut e.shell);
    p
}

#[test]
fn a_new_device_gives_the_setup_phone_companion_when_setup_ends() {
    let mut e = env();
    e.state(false, false);
    assert!(!e.hub.device_info().claimed);
    let mut p = e.connect(1, Link::Bluetooth);
    e.type_code(&mut p, None).unwrap();
    assert_eq!(e.hub.peers()[0].role, Role::Setup);
    assert!(e.call(&mut p, "remote.key", json!({"key": "ok", "action": "down"})).is_ok());
    assert!(e
        .call(&mut p, "settings.get", json!({}))
        .is_err_and(|x| x.code == taunus_companion_proto::Code::Forbidden));
    // the passcode step does not end the setup role
    e.state(true, false);
    assert_eq!(e.hub.peers()[0].role, Role::Setup);
    assert!(e.hub.store.companions().is_empty() && !e.hub.wanted().borrow().wifi);
    e.state(true, true);
    assert_eq!(e.hub.peers()[0].role, Role::Companion);
    assert!(e.hub.store.claimed() && e.hub.wanted().borrow().wifi);
    assert!(p.drain().iter().any(|m| matches!(
        m,
        ToPhone::Event { name, params }
            if name == "role" && params["role"] == "companion" && params["port"] == 5790
    )));
}

/// Set up by touch: the device is claimed, and no later phone gets anything for free, not even
/// after every phone was removed.
#[test]
fn claimed_stays_claimed() {
    let mut e = env();
    e.state(false, false);
    e.state(true, true);
    assert!(e.hub.store.claimed());
    // "Set up again" does not reopen it
    e.state(true, false);
    let mut p = e.connect(2, Link::Bluetooth);
    e.type_code(&mut p, None).unwrap();
    assert_eq!(e.hub.peers()[0].role, Role::Guest);
}

#[test]
fn pairing_needs_the_proof_of_the_passcode() {
    let mut e = Env::claimed();
    let mut p = guest(&mut e);
    e.call(&mut p, "pair.request", json!({"name": "Pixel 8"})).unwrap();
    let card = pair_card(&mut e);
    assert_eq!(card.name, "Pixel 8");
    // a proof for something else, for another request, a forged one: all refused
    for token in [
        e.token("factory-reset", &card.nonce),
        e.token("companion.pair", &"ab".repeat(32)),
        "taunus-auth-v1.x".to_string(),
    ] {
        e.hub.local(
            ClientKind::Shell,
            ToLink::PairToken { conn: card.conn, token },
            Instant::now(),
        );
        assert!(p
            .drain()
            .iter()
            .any(|m| matches!(m, ToPhone::Event { name, .. } if name == "pair.failed")));
        assert!(e.hub.store.companions().is_empty());
        e.call(&mut p, "pair.request", json!({"name": "Pixel 8"})).unwrap();
        pair_card(&mut e);
    }
    // a tap is not enough with a passcode set
    e.hub.local(ClientKind::Shell, ToLink::PairTap { conn: card.conn }, Instant::now());
    assert!(e.hub.store.companions().is_empty());
    e.hub.local(
        ClientKind::Shell,
        ToLink::PairFailed { conn: card.conn, reason: "declined".into() },
        Instant::now(),
    );
    p.drain();
    e.call(&mut p, "pair.request", json!({"name": "Pixel 8"})).unwrap();
    let card = pair_card(&mut e);
    // only the shell may answer
    let token = e.token("companion.pair", &card.nonce);
    e.hub.local(
        ClientKind::Companion,
        ToLink::PairToken { conn: card.conn, token: token.clone() },
        Instant::now(),
    );
    assert!(e.hub.store.companions().is_empty());
    e.hub.local(ClientKind::Shell, ToLink::PairToken { conn: card.conn, token }, Instant::now());
    assert_eq!(e.hub.store.companions()[0].name, "Pixel 8");
    assert_eq!(e.hub.peers()[0].role, Role::Companion);
}

#[test]
fn pairing_times_out() {
    let mut e = Env::claimed();
    let mut p = guest(&mut e);
    e.call(&mut p, "pair.request", json!({"name": "a"})).unwrap();
    e.hub.tick(Instant::now() + Duration::from_secs(121));
    assert!(p.drain().iter().any(|m| matches!(
        m,
        ToPhone::Event { name, params }
            if name == "pair.failed" && params["reason"] == "timeout"
    )));
}

#[test]
fn removal_cuts_off_at_once() {
    let mut e = Env::claimed();
    let mut one = e.companion(1, Link::Wifi);
    let mut two = e.companion(2, Link::Bluetooth);
    let id = Fingerprint([2; 32]).hex();
    let list = e.call(&mut one, "phones.list", json!({})).unwrap();
    assert_eq!(list["phones"].as_array().unwrap().len(), 2);
    e.call(&mut one, "phones.remove", json!({"id": id})).unwrap();
    assert!(two.closed() && !one.closed() && !e.hub.store.is_companion(&id));
    e.call(&mut one, "unpair", json!({})).unwrap();
    assert!(one.closed() && e.hub.store.companions().is_empty() && !e.hub.wanted().borrow().wifi);
}

#[test]
fn access_off_stops_everything_but_forgets_nobody() {
    let mut e = Env::claimed();
    let mut p = e.companion(1, Link::Wifi);
    let state = e.hub.local(ClientKind::Settings, ToLink::PhoneAccess(false), Instant::now());
    assert!(matches!(state, Some(FromLink::Admin(a)) if !a.access && a.phones.len() == 1));
    assert!(p.closed());
    assert_eq!(*e.hub.wanted().borrow(), Wanted::default());
    let (tx, _rx) = mpsc::channel(QUEUE);
    assert!(e.hub.connect(Fingerprint([1; 32]), "x", Link::Wifi, [0; 32], tx, false).is_none());
}

#[test]
fn one_shell_and_events_by_role() {
    let mut e = Env::claimed();
    let (s, _rx) = mpsc::channel(QUEUE);
    assert!(!e.hub.attach(ClientKind::Shell, s), "the first shell stays");
    let mut g = guest(&mut e);
    let mut c = e.companion(7, Link::Wifi);
    g.drain();
    let event =
        |name: &str| ToLink::Event { name: name.into(), p: json!({"active": true}), conn: None };
    e.hub.local(ClientKind::Companion, event("settings.changed"), Instant::now());
    e.hub.local(ClientKind::Shell, event("input.pointer"), Instant::now());
    assert_eq!(g.drain().len(), 1);
    assert_eq!(c.drain().len(), 2);
    // a phone that comes later learns the input state with its role
    let mut late = e.companion(8, Link::Wifi);
    e.hub.disconnect(late.conn);
    let mut again = e.connect(8, Link::Wifi);
    assert!(again
        .drain()
        .iter()
        .any(|m| matches!(m, ToPhone::Event { name, .. } if name == "input.pointer")));
    late.drain();
}
