//! The whole way: a phone with real TLS over a byte stream (as Bluetooth is), the shell on the
//! local socket.
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;
use taunus_companion_ipc::{ClientKind, FromLink, Info, Sender, ToLink};
use taunus_companion_proto::pake::{Pake, Side};
use taunus_companion_proto::tls::{self, Identity};
use taunus_companion_proto::{LineDecoder, Link, Role, ToDevice, ToPhone};
use taunus_link::conn::{self, Shared};
use taunus_link::hub::{Hub, Settings};
use taunus_link::local;
use taunus_link::store::Store;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::TlsConnector;

const WAIT: Duration = Duration::from_secs(5);

struct Phone {
    tls: TlsStream<DuplexStream>,
    lines: LineDecoder,
}

impl Phone {
    async fn connect(shared: &Shared, me: &Identity) -> Phone {
        let (near, far) = tokio::io::duplex(8192);
        tokio::task::spawn_local(conn::run(shared.clone(), far, Link::Bluetooth));
        let pin = shared.hub().fingerprint();
        let config = tls::client_config(me, Some(pin)).unwrap();
        let name = ServerName::try_from(tls::SERVER_NAME).unwrap();
        Phone {
            tls: TlsConnector::from(config).connect(name, near).await.unwrap(),
            lines: Default::default(),
        }
    }

    async fn send(&mut self, line: &str) {
        self.tls.write_all(line.as_bytes()).await.unwrap();
        self.tls.flush().await.unwrap();
    }

    async fn read(&mut self) -> Option<ToPhone> {
        let mut buf = [0; 1024];
        loop {
            if let Some(l) = self.lines.next_line().unwrap() {
                return Some(ToPhone::parse(&l).unwrap());
            }
            match timeout(WAIT, self.tls.read(&mut buf)).await.expect("an answer") {
                Ok(n) if n > 0 => self.lines.push(&buf[..n]),
                _ => return None,
            }
        }
    }

    async fn call(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.send(&ToDevice::Request { id: Some(id), method: method.into(), params }.to_line())
            .await;
        loop {
            if let ToPhone::Reply { id: got, result } = self.read().await.expect("open") {
                assert_eq!(got, id);
                return result.unwrap();
            }
        }
    }
}

/// The device with its local socket served, as far as tests can have it.
fn device(dir: &Path, socket: &Path) -> Shared {
    let info = Info { name: "K".into(), form: "tv".into(), ..Default::default() };
    let settings = Settings {
        authd_key: dir.join("none"),
        authd: |_| Err("no auth service".into()),
        build: "b".into(),
        info,
    };
    let shared = Shared::new(Hub::new(Store::open(dir).unwrap(), settings)).unwrap();
    let uid = unsafe { libc::getuid() };
    tokio::task::spawn_local(local::serve(shared.clone(), local::bind(socket).unwrap(), uid));
    shared
}

/// The shell, as it connects on the device (blocking, on a thread).
async fn shell(socket: &Path) -> (Sender, UnboundedReceiver<FromLink>) {
    let (to_test, from_link) = tokio::sync::mpsc::unbounded_channel();
    let path = socket.to_path_buf();
    let (ready_tx, ready) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let (send, receive) = taunus_companion_ipc::connect_to(&path, ClientKind::Shell).unwrap();
        send.send(&ToLink::State { passcode: true, setup_done: true }).unwrap();
        let _ = ready_tx.send(send);
        for m in receive {
            if to_test.send(m).is_err() {
                break;
            }
        }
    });
    (ready.await.unwrap(), from_link)
}

/// The next message to the shell that `pick` takes.
async fn next<T>(
    from_link: &mut UnboundedReceiver<FromLink>,
    pick: impl Fn(FromLink) -> Option<T>,
) -> T {
    loop {
        let m = timeout(WAIT, from_link.recv()).await.unwrap().unwrap();
        if let Some(t) = pick(m) {
            return t;
        }
    }
}

/// code.start, then the code from the shell's card.
async fn become_guest(p: &mut Phone, from_link: &mut UnboundedReceiver<FromLink>) {
    p.call(1, "code.start", json!({})).await;
    let card = next(from_link, |m| match m {
        FromLink::Code(Some(c)) => Some(c),
        _ => None,
    })
    .await;
    assert!(card.uri.starts_with("taunus://code?v=1&c="));
    let exporter = tls::exporter(p.tls.get_ref().1).unwrap();
    let (pake, msg) = Pake::start(Side::Phone, &card.code);
    let theirs = p.call(2, "code.pake", json!({"msg": B64.encode(msg)})).await;
    let theirs = B64.decode(theirs["msg"].as_str().unwrap()).unwrap();
    let keys = pake.finish(&theirs, &exporter).unwrap();
    let mac = p.call(3, "code.confirm", json!({"mac": B64.encode(keys.mine())})).await;
    assert!(keys.check(&B64.decode(mac["mac"].as_str().unwrap()).unwrap()));
}

#[test]
fn a_phone_becomes_guest_and_its_keys_reach_the_shell() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let tasks = tokio::task::LocalSet::new();
    rt.block_on(tasks.run_until(async {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("local.sock");
        let shared = device(dir.path(), &socket);
        let (_shell, mut from_link) = shell(&socket).await;
        while !shared.hub().device_info().claimed {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        let me = Identity::generate().unwrap();
        let mut p = Phone::connect(&shared, &me).await;
        p.send(&ToDevice::Hello { version: 1, name: "Pixel".into() }.to_line()).await;
        assert!(matches!(p.read().await, Some(ToPhone::Welcome { role: Role::None, .. })));
        become_guest(&mut p, &mut from_link).await;
        assert!(matches!(
            p.read().await,
            Some(ToPhone::Event { name, params }) if name == "role" && params["role"] == "guest"
        ));
        p.call(4, "remote.key", json!({"key": "down", "action": "down"})).await;
        let r = next(&mut from_link, |m| match m {
            FromLink::Request(r) => Some(r),
            _ => None,
        })
        .await;
        assert_eq!((r.m.as_str(), r.role), ("remote.key", Role::Guest));
        // a line over 64 KiB ends the connection, and the shell releases the keys
        let long = format!("{{\"m\":\"{}\"}}\n", "x".repeat(70_000));
        let _ = p.tls.write_all(long.as_bytes()).await;
        let _ = p.tls.flush().await;
        assert!(p.read().await.is_none());
        next(&mut from_link, |m| matches!(m, FromLink::Gone(_)).then_some(())).await;

        // an app of another version is told which side to update
        let mut old = Phone::connect(&shared, &me).await;
        old.send("{\"hello\":99,\"name\":\"x\"}\n").await;
        assert!(matches!(old.read().await, Some(ToPhone::Rejected { version: 1, .. })));
        // junk before the hello just closes
        let mut junk = Phone::connect(&shared, &me).await;
        junk.send("GET / HTTP/1.1\n").await;
        assert!(junk.read().await.is_none());
    }));
}
