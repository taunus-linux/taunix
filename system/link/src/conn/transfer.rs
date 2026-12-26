//! A file transfer connection: the role check, companiond's socket for it, and the bytes both ways.
use super::{send, Out, Shared, HANDSHAKE};
use std::time::Duration;
use taunus_companion_proto::transfer::{Header, Reply};
use taunus_companion_proto::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

/// Long: the checksum of a large file is taken before `ok` or `done`, and nothing moves meanwhile.
const TRANSFER_IDLE: Duration = Duration::from_secs(600);

/// Why the transfer may not happen. None: companiond was asked to take it.
fn refusal(shared: &Shared, conn: u64, header: Header) -> Option<Error> {
    let mut hub = shared.hub();
    if !hub.may_transfer(conn) {
        Some(Error::forbidden())
    } else if !hub.transfer_wanted(conn, header) {
        Some(Error::failed("the device is not ready"))
    } else {
        None
    }
}

/// companiond gave up (disk full, say): the phone still gets to hear why.
async fn report_failure<S: AsyncWrite + Unpin>(
    daemon: &mut UnixStream,
    phone: &mut S,
    buf: &mut [u8],
) {
    while let Ok(Ok(n @ 1..)) = timeout(Duration::from_secs(2), daemon.read(buf)).await {
        if send(phone, &buf[..n]).await.is_err() {
            break;
        }
    }
}

/// Pass the bytes both ways until one side ends, nothing moves, or the phone is removed.
async fn relay<S: AsyncRead + AsyncWrite + Unpin>(
    phone: &mut S,
    daemon: &mut UnixStream,
    rx: &mut mpsc::Receiver<Out>,
) {
    let (mut up, mut down) = (vec![0u8; 32 * 1024], vec![0u8; 32 * 1024]);
    loop {
        tokio::select! {
            r = phone.read(&mut up) => match r {
                Ok(n) if n > 0 => {
                    let written = timeout(TRANSFER_IDLE, daemon.write_all(&up[..n])).await;
                    if !matches!(written, Ok(Ok(()))) {
                        report_failure(daemon, phone, &mut down).await;
                        break;
                    }
                }
                _ => break,
            },
            r = daemon.read(&mut down) => match r {
                Ok(n) if n > 0 => {
                    if send(phone, &down[..n]).await.is_err() {
                        break;
                    }
                }
                _ => break,
            },
            // removed, or phone access off
            _ = rx.recv() => break,
            _ = tokio::time::sleep(TRANSFER_IDLE) => break,
        }
    }
}

/// Hand a transfer to companiond and pass the bytes until it is done or the phone is removed.
pub(super) async fn transfer<S: AsyncRead + AsyncWrite + Unpin>(
    shared: &Shared,
    mut phone: S,
    conn: u64,
    header: Header,
    early: Vec<u8>,
    mut rx: mpsc::Receiver<Out>,
) {
    let refuse = |e: Error| Reply::Err(e).to_line();
    let (tx, unix) = oneshot::channel();
    shared.transfers.lock().unwrap_or_else(|e| e.into_inner()).insert(conn, tx);
    if let Some(e) = refusal(shared, conn, header) {
        let _ = send(&mut phone, refuse(e).as_bytes()).await;
        let _ = phone.shutdown().await;
        return;
    }
    let Ok(Ok(mut daemon)) = timeout(HANDSHAKE, unix).await else {
        let _ = send(&mut phone, refuse(Error::busy()).as_bytes()).await;
        return;
    };
    if daemon.write_all(&early).await.is_err() {
        return;
    }
    relay(&mut phone, &mut daemon, &mut rx).await;
    let _ = timeout(Duration::from_secs(2), phone.shutdown()).await;
}
