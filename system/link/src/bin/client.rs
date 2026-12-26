//! A phone on a PC, to test the link (system/link/README.md):
//!     taunus-link-client ble AA:BB:CC:DD:EE:FF PSM [random]
//!     taunus-link-client tcp HOST
//! Types the code, then takes one request per line: `remote.key {"key":"down","action":"down"}`.
//! `tap down` is short for a key down and up. Its identity is kept in ./taunus-client.{cert,key}.
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use taunus_companion_proto::pake::{Pake, Side};
use taunus_companion_proto::tls::{self, Identity};
use taunus_companion_proto::{discovery, LineDecoder, ToDevice, ToPhone, VERSION};
use taunus_link::l2cap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::TlsConnector;

fn identity() -> Result<Identity, String> {
    let (c, k) = ("taunus-client.cert", "taunus-client.key");
    if let (Ok(cert), Ok(key)) = (std::fs::read(c), std::fs::read(k)) {
        return Ok(Identity { cert, key });
    }
    let id = Identity::generate().map_err(|e| e.to_string())?;
    std::fs::write(c, &id.cert)
        .and_then(|()| std::fs::write(k, &id.key))
        .map_err(|e| e.to_string())?;
    Ok(id)
}

fn ask(prompt: &str) -> String {
    eprint!("{prompt}");
    let mut s = String::new();
    let _ = std::io::stdin().read_line(&mut s);
    s.trim().to_string()
}

struct Phone<S> {
    stream: S,
    lines: LineDecoder,
    next: u32,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Phone<S> {
    async fn send(&mut self, m: ToDevice) -> Result<(), String> {
        self.stream.write_all(m.to_line().as_bytes()).await.map_err(|e| e.to_string())?;
        self.stream.flush().await.map_err(|e| e.to_string())
    }

    async fn read(&mut self) -> Result<ToPhone, String> {
        let mut buf = [0; 4096];
        loop {
            if let Some(l) = self.lines.next_line().map_err(|e| e.to_string())? {
                println!("< {l}");
                return ToPhone::parse(&l).map_err(|e| e.to_string());
            }
            let n = self.stream.read(&mut buf).await.map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("the device closed the connection".into());
            }
            self.lines.push(&buf[..n]);
        }
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(ToDevice::Request { id: Some(id), method: method.into(), params }).await?;
        loop {
            if let ToPhone::Reply { id: got, result } = self.read().await? {
                if got == id {
                    return result.map_err(|e| e.to_string());
                }
            }
        }
    }
}

async fn enter_code<S: AsyncRead + AsyncWrite + Unpin>(
    p: &mut Phone<S>,
    exporter: &[u8; 32],
) -> Result<(), String> {
    p.call("code.start", json!({})).await?;
    let (pake, mine) = Pake::start(Side::Phone, &ask("code on the screen: "));
    let theirs = p.call("code.pake", json!({"msg": B64.encode(mine)})).await?;
    let theirs = theirs["msg"].as_str().and_then(|m| B64.decode(m).ok()).ok_or("no message")?;
    let keys = pake.finish(&theirs, exporter).ok_or("bad message")?;
    let ok = p.call("code.confirm", json!({"mac": B64.encode(keys.mine())})).await?;
    if !ok["mac"].as_str().and_then(|m| B64.decode(m).ok()).is_some_and(|m| keys.check(&m)) {
        return Err("the device's proof is wrong".into());
    }
    Ok(())
}

/// One typed line: `tap KEY`, or a method and its JSON.
async fn command<S: AsyncRead + AsyncWrite + Unpin>(
    p: &mut Phone<S>,
    line: &str,
) -> Result<(), String> {
    let (m, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), "{}"));
    if m == "tap" {
        for action in ["down", "up"] {
            p.call("remote.key", json!({"key": rest, "action": action})).await?;
        }
    } else if !m.is_empty() {
        match serde_json::from_str(rest) {
            Ok(params) => {
                if let Err(e) = p.call(m, params).await {
                    println!("{e}");
                }
            }
            Err(e) => println!("not JSON: {e}"),
        }
    }
    Ok(())
}

async fn session<S: AsyncRead + AsyncWrite + Unpin>(io: S) -> Result<(), String> {
    let me = identity()?;
    let config = tls::client_config(&me, None).map_err(|e| e.to_string())?;
    let name = ServerName::try_from(tls::SERVER_NAME).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let stream =
        TlsConnector::from(config).connect(name, io).await.map_err(|e| format!("TLS: {e}"))?;
    let exporter = tls::exporter(stream.get_ref().1).map_err(|e| e.to_string())?;
    println!("TLS in {:?}, device {:?}", started.elapsed(), tls::peer(stream.get_ref().1));
    let mut p = Phone { stream, lines: Default::default(), next: 0 };
    p.send(ToDevice::Hello { version: VERSION, name: "PC test client".into() }).await?;
    let ToPhone::Welcome { role, .. } = p.read().await? else { return Err("no welcome".into()) };
    if role == taunus_companion_proto::Role::None {
        enter_code(&mut p, &exporter).await?;
    }
    println!(
        "type requests (`tap down`, `tap ok`, `remote.text {{\"text\":\"hi\"}}`, \
         `pair.request {{\"name\":\"PC\"}}`)"
    );
    let (tx, mut stdin) = tokio::sync::mpsc::channel::<String>(8);
    std::thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            if tx.blocking_send(l).is_err() {
                break;
            }
        }
    });
    let mut keepalive = tokio::time::interval(Duration::from_secs(30));
    let mut buf = [0; 4096];
    loop {
        while let Some(l) = p.lines.next_line().map_err(|e| e.to_string())? {
            println!("< {l}");
        }
        tokio::select! {
            l = stdin.recv() => {
                let Some(l) = l else { return Ok(()) };
                command(&mut p, &l).await?;
            }
            n = p.stream.read(&mut buf) => match n {
                Ok(n) if n > 0 => p.lines.push(&buf[..n]),
                _ => return Err("closed".into()),
            },
            _ = keepalive.tick() => {
                let params = json!({"dx": 0, "dy": 0});
                let method = "remote.pointer".into();
                p.send(ToDevice::Request { id: None, method, params }).await?;
            }
        }
    }
}

async fn run(args: Vec<String>) -> Result<(), String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a[..] {
        ["tcp", host] => {
            let io = tokio::net::TcpStream::connect((host, discovery::TCP_PORT))
                .await
                .map_err(|e| e.to_string())?;
            session(io).await
        }
        ["ble", addr, psm, ref rest @ ..] => {
            let addr = l2cap::parse_bdaddr(addr).ok_or("bad address")?;
            let psm: u16 = psm.parse().map_err(|_| "bad PSM")?;
            let kind = if rest.first() == Some(&"random") {
                l2cap::BDADDR_LE_RANDOM
            } else {
                l2cap::BDADDR_LE_PUBLIC
            };
            let started = Instant::now();
            let io = l2cap::Stream::connect(addr, kind, psm).map_err(|e| format!("L2CAP: {e}"))?;
            println!("L2CAP connected in {:?}", started.elapsed());
            session(io).await
        }
        _ => Err("usage: taunus-link-client tcp HOST | ble ADDR PSM [random]".into()),
    }
}

fn main() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    if let Err(e) = rt.block_on(run(std::env::args().skip(1).collect())) {
        eprintln!("{e}");
        std::process::exit(1);
    }
    std::process::exit(0);
}
