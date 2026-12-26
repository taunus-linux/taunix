//! The authenticated connection to a daemon.
use std::io::{self, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::exit;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tdt::keys::{self, fingerprint};
use tdt::proto::{self, read_frame, write_frame, Kind};

pub(crate) fn die(msg: &str) -> ! {
    eprintln!("tdt: {msg}");
    exit(1)
}

/// `--root`: talk to the root daemon instead of the user daemon.
pub(crate) static ROOT: AtomicBool = AtomicBool::new(false);

pub(crate) struct Session {
    pub(crate) stream: TcpStream,
    pub(crate) out: Arc<Mutex<TcpStream>>,
}

pub(crate) fn connect(host: &str) -> Result<Session, String> {
    connect_as(host, ROOT.load(Ordering::Relaxed))
}

pub(crate) fn connect_as(host: &str, root: bool) -> Result<Session, String> {
    let port = if root { proto::ROOT_PORT } else { proto::PORT };
    let addr = if host.contains(':') { host.to_string() } else { format!("{host}:{port}") };
    let sock = addr
        .to_socket_addrs()
        .map_err(|e| format!("{addr}: {e}"))?
        .next()
        .ok_or_else(|| format!("{addr}: no address"))?;
    let mut stream = TcpStream::connect_timeout(&sock, Duration::from_secs(3)).map_err(|e| {
        if root {
            format!(
                "cannot reach the root daemon at {addr} ({e}). Rooted debugging is off: \
             Settings > Developer > Rooted debugging on the device (release builds: \
             pick this computer, `tdt key`, and enter the passcode; debug builds: \
             Keep in the popup after a restart)"
            )
        } else {
            format!(
                "cannot reach {addr} ({e}). Is the device plugged in and developer mode \
             on? (Settings > About > tap the device name 5 times)"
            )
        }
    })?;
    stream.set_nodelay(true).ok();
    let (kind, hello) = read_frame(&mut stream).map_err(|e| format!("handshake: {e}"))?;
    if kind != Kind::Hello || hello.first() != Some(&proto::VERSION) || hello.len() != 66 {
        return Err("the device speaks another protocol version: update tdt here and on the \
             device (cargo xtask tdt, sync)"
            .into());
    }
    let role = if root { proto::ROLE_ROOT } else { proto::ROLE_USER };
    if hello[1] != role {
        return Err(format!("{addr} is not the {} daemon", if root { "root" } else { "user" }));
    }
    let device: [u8; 32] = hello[2..34].try_into().unwrap();
    let device_nonce: [u8; 32] = hello[34..66].try_into().unwrap();
    let key = keys::host_key().map_err(|e| format!("key: {e}"))?;
    let public = key.verifying_key().to_bytes();
    let client_nonce = keys::random_bytes::<32>().map_err(|e| e.to_string())?;
    let sig = keys::sign(&key, &keys::client_message(role, &device, &device_nonce, &client_nonce));
    write_frame(&mut stream, Kind::Auth, &[&public[..], &client_nonce, &sig[..]].concat())
        .map_err(|e| e.to_string())?;
    // the daemon proves it holds the key; only then the key is compared with the remembered one
    let (kind, proof) = read_frame(&mut stream).map_err(|e| format!("auth: {e}"))?;
    if kind == Kind::Deny {
        return Err(format!("not allowed: {}", String::from_utf8_lossy(&proof)));
    }
    let proof: [u8; 64] = match (kind, <[u8; 64]>::try_from(proof.as_slice())) {
        (Kind::Proof, Ok(p)) => p,
        _ => return Err("the device did not prove its key".into()),
    };
    if !keys::verify(
        &device,
        &keys::device_message(role, &public, &device_nonce, &client_nonce),
        &proof,
    ) {
        return Err("the device's key proof is wrong: not talking to it".into());
    }
    let pinned_host = addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(&addr).to_string();
    match keys::pin(&keys::known_hosts(), &pinned_host, role, &device) {
        Ok(keys::Pin::Same) => {}
        Ok(keys::Pin::New) => eprintln!(
            "tdt: new device key for {pinned_host} ({}): {}",
            if root { "root" } else { "user" },
            fingerprint(&device)
        ),
        Err(e) => {
            return Err(format!(
                "{e}. A factory reset or another device makes a new key; if that is what \
             happened: tdt forget {pinned_host}"
            ))
        }
    }
    loop {
        let (kind, p) = read_frame(&mut stream).map_err(|e| format!("auth: {e}"))?;
        match kind {
            Kind::Ok => break,
            Kind::Wait => {
                eprintln!(
                    "tdt: waiting for permission on the device (key {}) ...",
                    String::from_utf8_lossy(&p)
                );
                stream.set_read_timeout(Some(Duration::from_secs(70))).ok();
            }
            Kind::Deny => return Err(format!("not allowed: {}", String::from_utf8_lossy(&p))),
            _ => return Err("unexpected reply while authenticating".into()),
        }
    }
    stream.set_read_timeout(None).ok();
    let out = Arc::new(Mutex::new(stream.try_clone().map_err(|e| e.to_string())?));
    Ok(Session { stream, out })
}

impl Session {
    pub(crate) fn request(&self, head: &str, body: &str) -> io::Result<()> {
        write_frame(&mut *self.out.lock().unwrap(), Kind::Req, format!("{head}\n{body}").as_bytes())
    }

    /// Stream replies until Exit; Data -> `data`, Err -> stderr. Returns the exit code.
    pub(crate) fn drain(&mut self, mut data: impl Write) -> i32 {
        loop {
            match read_frame(&mut self.stream) {
                Ok((Kind::Data, p)) => {
                    if data.write_all(&p).and_then(|_| data.flush()).is_err() {
                        return 1;
                    }
                }
                Ok((Kind::Err, p)) => {
                    let _ = io::stderr().write_all(&p);
                }
                Ok((Kind::Exit, p)) => return proto::exit_code(&p),
                Ok(_) => {}
                Err(_) => return 255,
            }
        }
    }
}

pub(crate) fn simple(host: &str, head: &str, body: &str, data: impl Write) -> i32 {
    let mut s = connect(host).unwrap_or_else(|e| die(&e));
    s.request(head, body).unwrap_or_else(|e| die(&e.to_string()));
    s.drain(data)
}
