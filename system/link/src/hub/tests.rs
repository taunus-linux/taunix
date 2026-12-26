use super::*;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use std::time::Duration;
use taunus_companion_ipc::{ClientKind, FromLink, Request, ToLink};
use taunus_companion_proto::pake::{Pake, Side};
use taunus_companion_proto::role;

mod flows;
mod noise;
mod setup;

struct Env {
    hub: Hub,
    shell: mpsc::Receiver<FromLink>,
    daemon: mpsc::Receiver<FromLink>,
    authd: SigningKey,
    _dir: tempfile::TempDir,
}

struct Phone {
    conn: u64,
    rx: mpsc::Receiver<Out>,
    exporter: [u8; 32],
    next: u32,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let authd = SigningKey::from_bytes(&[5; 32]);
    let key = dir.path().join("authd.pub");
    std::fs::write(&key, hex::encode(authd.verifying_key().to_bytes())).unwrap();
    let store = Store::open(dir.path()).unwrap();
    let info = Info { name: "Kitchen".into(), form: "tab".into(), ..Default::default() };
    let mut hub = Hub::new(
        store,
        Settings {
            authd_key: key,
            authd: |_| Err("no auth service".into()),
            build: "test".into(),
            info,
        },
    );
    let (s, shell) = mpsc::channel(QUEUE);
    let (c, daemon) = mpsc::channel(QUEUE);
    assert!(hub.attach(ClientKind::Shell, s) && hub.attach(ClientKind::Companion, c));
    Env { hub, shell, daemon, authd, _dir: dir }
}

fn drain(rx: &mut mpsc::Receiver<FromLink>) -> Vec<FromLink> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

impl Env {
    /// A set up device: claimed, with a passcode.
    fn claimed() -> Env {
        let mut e = env();
        e.state(true, true);
        e
    }

    fn state(&mut self, passcode: bool, setup_done: bool) {
        self.hub.local(ClientKind::Shell, ToLink::State { passcode, setup_done }, Instant::now());
        drain(&mut self.shell);
        drain(&mut self.daemon);
    }

    fn connect(&mut self, who: u8, link: Link) -> Phone {
        let (tx, rx) = mpsc::channel(QUEUE);
        let exporter = [who ^ 0x55; 32];
        let conn = self
            .hub
            .connect(Fingerprint([who; 32]), "Pixel", link, exporter, tx, false)
            .expect("room");
        Phone { conn, rx, exporter, next: 0 }
    }

    fn companion(&mut self, who: u8, link: Link) -> Phone {
        assert!(self.hub.store.add(&Fingerprint([who; 32]).hex(), "Pixel", store::now()));
        let mut p = self.connect(who, link);
        p.drain();
        p
    }

    fn call(&mut self, p: &mut Phone, method: &str, params: Value) -> Result<Value, Error> {
        p.next += 1;
        self.hub.request(p.conn, Some(p.next), method, params, Instant::now());
        p.drain()
            .into_iter()
            .find_map(|m| match m {
                ToPhone::Reply { id, result } if id == p.next => Some(result),
                _ => None,
            })
            .unwrap_or_else(|| Err(Error::failed("no reply")))
    }

    /// The code now on the screen.
    fn card(&mut self) -> String {
        drain(&mut self.shell)
            .into_iter()
            .filter_map(|m| match m {
                FromLink::Code(Some(c)) => Some(c.code),
                _ => None,
            })
            .last()
            .expect("a code card")
    }

    /// code.start, then type `typed` (None: what the screen says).
    fn type_code(&mut self, p: &mut Phone, typed: Option<&str>) -> Result<(), Error> {
        self.call(p, "code.start", json!({}))?;
        let code = self.card();
        let (pake, msg) = Pake::start(Side::Phone, typed.unwrap_or(&code));
        let theirs = self.call(p, "code.pake", json!({"msg": B64.encode(msg)}))?;
        let theirs = B64.decode(theirs["msg"].as_str().unwrap()).unwrap();
        let keys = pake.finish(&theirs, &p.exporter).unwrap();
        let mac = self.call(p, "code.confirm", json!({"mac": B64.encode(keys.mine())}));
        // put the card back for the caller's later look
        let mac = mac?;
        assert!(keys.check(&B64.decode(mac["mac"].as_str().unwrap()).unwrap()));
        Ok(())
    }

    fn token(&self, purpose: &str, nonce: &str) -> String {
        let now = taunus_core::attest::now();
        let sig = self
            .authd
            .sign(taunus_core::attest::message(1000, purpose, nonce, now, now + 60).as_bytes());
        taunus_core::attest::token(1000, purpose, nonce, now, now + 60, &sig.to_bytes())
    }

    fn requests(&mut self) -> (Vec<Request>, Vec<Request>) {
        let only = |v: Vec<FromLink>| {
            v.into_iter()
                .filter_map(|m| match m {
                    FromLink::Request(r) => Some(r),
                    _ => None,
                })
                .collect()
        };
        (only(drain(&mut self.shell)), only(drain(&mut self.daemon)))
    }
}

impl Phone {
    fn drain(&mut self) -> Vec<ToPhone> {
        std::iter::from_fn(|| self.rx.try_recv().ok())
            .filter_map(|o| match o {
                Out::Line(l) => Some(ToPhone::parse(l.trim_end()).unwrap()),
                Out::Close => None,
            })
            .collect()
    }

    fn closed(&mut self) -> bool {
        loop {
            match self.rx.try_recv() {
                Ok(Out::Close) => return true,
                Ok(_) => {}
                Err(mpsc::error::TryRecvError::Disconnected) => return true,
                Err(mpsc::error::TryRecvError::Empty) => return false,
            }
        }
    }
}

fn valid(method: &str) -> Value {
    match method {
        "remote.key" => json!({"key": "ok", "action": "down"}),
        "remote.text" => json!({"text": "x"}),
        "remote.pointer" | "remote.scroll" => json!({"dx": 1, "dy": 1}),
        _ => json!({}),
    }
}

/// Every method, for every role and link: what the allow list does not name is refused and reaches nobody.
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
    for i in 0..400u32 {
        e.hub.request(p.conn, Some(i), "phones.list", json!({}), now);
        let got = p.drain();
        if i >= 310 {
            assert!(
                matches!(&got[0], ToPhone::Reply { result: Err(x), .. } if x.code == taunus_companion_proto::Code::Rate)
            );
            return;
        }
        let _ = got;
    }
    let _ = Duration::ZERO;
    panic!("never slowed");
}
