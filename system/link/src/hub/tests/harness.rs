//! A hub without radio or daemons, and phones that talk to it.
use super::*;
use crate::store;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::json;
use taunus_companion_ipc::{ClientKind, FromLink, Request, ToLink};
use taunus_companion_proto::pake::{Pake, Side};
use taunus_companion_proto::{Error, ToPhone};

pub(super) struct Env {
    pub(super) hub: Hub,
    pub(super) shell: mpsc::Receiver<FromLink>,
    pub(super) daemon: mpsc::Receiver<FromLink>,
    pub(super) authd: SigningKey,
    pub(super) _dir: tempfile::TempDir,
}

pub(super) struct Phone {
    pub(super) conn: u64,
    pub(super) rx: mpsc::Receiver<Out>,
    pub(super) exporter: [u8; 32],
    pub(super) next: u32,
}

pub(super) fn env() -> Env {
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

pub(super) fn drain(rx: &mut mpsc::Receiver<FromLink>) -> Vec<FromLink> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

impl Env {
    /// A set up device: claimed, with a passcode.
    pub(super) fn claimed() -> Env {
        let mut e = env();
        e.state(true, true);
        e
    }

    pub(super) fn state(&mut self, passcode: bool, setup_done: bool) {
        self.hub.local(ClientKind::Shell, ToLink::State { passcode, setup_done }, Instant::now());
        drain(&mut self.shell);
        drain(&mut self.daemon);
    }

    pub(super) fn connect(&mut self, who: u8, link: Link) -> Phone {
        let (tx, rx) = mpsc::channel(QUEUE);
        let exporter = [who ^ 0x55; 32];
        let conn = self
            .hub
            .connect(Fingerprint([who; 32]), "Pixel", link, exporter, tx, false)
            .expect("room");
        Phone { conn, rx, exporter, next: 0 }
    }

    pub(super) fn companion(&mut self, who: u8, link: Link) -> Phone {
        assert!(self.hub.store.add(&Fingerprint([who; 32]).hex(), "Pixel", store::now()));
        let mut p = self.connect(who, link);
        p.drain();
        p
    }

    pub(super) fn call(
        &mut self,
        p: &mut Phone,
        method: &str,
        params: Value,
    ) -> Result<Value, Error> {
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
    pub(super) fn card(&mut self) -> String {
        drain(&mut self.shell)
            .into_iter()
            .filter_map(|m| match m {
                FromLink::Code(Some(c)) => Some(c.code),
                _ => None,
            })
            .next_back()
            .expect("a code card")
    }

    /// code.start, then type `typed` (None: what the screen says).
    pub(super) fn type_code(&mut self, p: &mut Phone, typed: Option<&str>) -> Result<(), Error> {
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

    pub(super) fn token(&self, purpose: &str, nonce: &str) -> String {
        let now = taunus_core::attest::now();
        let sig = self
            .authd
            .sign(taunus_core::attest::message(1000, purpose, nonce, now, now + 60).as_bytes());
        taunus_core::attest::token(1000, purpose, nonce, now, now + 60, &sig.to_bytes())
    }

    pub(super) fn requests(&mut self) -> (Vec<Request>, Vec<Request>) {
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
    pub(super) fn drain(&mut self) -> Vec<ToPhone> {
        std::iter::from_fn(|| self.rx.try_recv().ok())
            .filter_map(|o| match o {
                Out::Line(l) => Some(ToPhone::parse(l.trim_end()).unwrap()),
                Out::Close => None,
            })
            .collect()
    }

    pub(super) fn closed(&mut self) -> bool {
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

pub(super) fn valid(method: &str) -> Value {
    match method {
        "remote.key" => json!({"key": "ok", "action": "down"}),
        "remote.text" => json!({"text": "x"}),
        "remote.pointer" | "remote.scroll" => json!({"dx": 1, "dy": 1}),
        _ => json!({}),
    }
}
