//! One phone connection over any byte stream: TLS, then either lines (control) or a file transfer.
mod transfer;

use crate::hub::{Hub, Out, QUEUE};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use taunus_companion_proto::tls;
use taunus_companion_proto::transfer::Header;
use taunus_companion_proto::{Code, Error, LineDecoder, Link, ToDevice, ToPhone, VERSION};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use transfer::transfer;

const HANDSHAKE: Duration = Duration::from_secs(15);
const WRITE: Duration = Duration::from_secs(15);
/// A phone that says nothing this long is gone.
const IDLE: Duration = Duration::from_secs(90);
/// A connection that proves nothing does not stay.
const UNPROVEN: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct Shared {
    pub hub: Arc<Mutex<Hub>>,
    /// transfers waiting for companiond to connect for them
    pub transfers: Arc<Mutex<HashMap<u64, oneshot::Sender<UnixStream>>>>,
    pub tls: TlsAcceptor,
}

impl Shared {
    pub fn new(hub: Hub) -> Result<Shared, String> {
        let config = tls::server_config(&hub.store.identity).map_err(|e| format!("TLS: {e}"))?;
        Ok(Shared {
            hub: Arc::new(Mutex::new(hub)),
            transfers: Default::default(),
            tls: TlsAcceptor::from(config),
        })
    }

    pub fn hub(&self) -> std::sync::MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(|e| e.into_inner())
    }
}

async fn send<S: AsyncWrite + Unpin>(s: &mut S, data: &[u8]) -> std::io::Result<()> {
    timeout(WRITE, async {
        s.write_all(data).await?;
        s.flush().await
    })
    .await?
}

/// The hello or the transfer header; what came with it stays in `lines`. None: closed or too long.
async fn first_line<S: AsyncRead + Unpin>(s: &mut S, lines: &mut LineDecoder) -> Option<String> {
    let mut buf = [0u8; 4096];
    loop {
        match lines.next_line() {
            Ok(Some(l)) => return Some(l),
            Ok(None) => {}
            Err(_) => return None,
        }
        match s.read(&mut buf).await {
            Ok(n) if n > 0 => lines.push(&buf[..n]),
            _ => return None,
        }
    }
}

/// Serve one connection to its end.
pub async fn run<S: AsyncRead + AsyncWrite + Unpin>(shared: Shared, io: S, link: Link) {
    let Ok(Ok(mut stream)) = timeout(HANDSHAKE, shared.tls.accept(io)).await else { return };
    let (_, session) = stream.get_ref();
    let (Some(fp), Ok(exporter)) = (tls::peer(session), tls::exporter(session)) else { return };

    let mut lines = LineDecoder::default();
    let first = timeout(HANDSHAKE, first_line(&mut stream, &mut lines)).await;
    let Ok(Some(first)) = first else { return };

    let (tx, rx) = mpsc::channel(QUEUE);
    if let Some(header) = Header::parse(&first) {
        let conn = shared.hub().connect(fp, "", link, exporter, tx, true);
        if let Some(conn) = conn {
            transfer(&shared, stream, conn, header, lines.take_rest(), rx).await;
            shared.transfers.lock().unwrap_or_else(|e| e.into_inner()).remove(&conn);
            shared.hub().disconnect(conn);
        }
        return;
    }
    let Ok(ToDevice::Hello { version, name }) = ToDevice::parse(&first) else { return };
    if version != VERSION {
        let side = if version > VERSION { "update the device" } else { "update the app" };
        let no = ToPhone::Rejected { version: VERSION, error: Error::new(Code::Version, side) };
        let _ = send(&mut stream, no.to_line().as_bytes()).await;
        let _ = stream.shutdown().await;
        return;
    }
    let conn = shared.hub().connect(fp, &name, link, exporter, tx, false);
    let Some(conn) = conn else { return };
    control(&shared, &mut stream, conn, lines, rx).await;
    shared.hub().disconnect(conn);
    let _ = timeout(Duration::from_secs(2), stream.shutdown()).await;
}

async fn control<S: AsyncRead + AsyncWrite + Unpin>(
    shared: &Shared,
    stream: &mut S,
    conn: u64,
    mut lines: LineDecoder,
    mut rx: mpsc::Receiver<Out>,
) {
    let started = Instant::now();
    let mut heard = tokio::time::Instant::now();
    let mut buf = [0u8; 4096];
    loop {
        // what came already (the hello may have brought requests with it)
        loop {
            match lines.next_line() {
                Ok(Some(l)) => {
                    // false: closed by it; what it queued still goes out
                    if !shared.hub().line(conn, &l, Instant::now()) {
                        return drain(stream, &mut rx).await;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    eprintln!("taunus-linkd: {e}");
                    return;
                }
            }
        }
        if started.elapsed() > UNPROVEN && shared.hub().unproven(conn) {
            return;
        }
        tokio::select! {
            r = stream.read(&mut buf) => match r {
                Ok(n) if n > 0 => {
                    heard = tokio::time::Instant::now();
                    lines.push(&buf[..n]);
                }
                _ => return,
            },
            out = rx.recv() => match out {
                Some(Out::Line(l)) => {
                    if send(stream, l.as_bytes()).await.is_err() {
                        return;
                    }
                }
                Some(Out::Close) | None => return,
            },
            _ = tokio::time::sleep_until(heard + IDLE) => return,
        }
    }
}

async fn drain<S: AsyncWrite + Unpin>(stream: &mut S, rx: &mut mpsc::Receiver<Out>) {
    while let Ok(Out::Line(l)) = rx.try_recv() {
        if send(stream, l.as_bytes()).await.is_err() {
            return;
        }
    }
}
