//! The local socket of the session programs ([`taunus_companion_ipc`]).
use crate::conn::Shared;
use crate::hub::QUEUE;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Instant;
use taunus_companion_ipc::{ClientKind, FromLink, ToLink, MAX_LINE};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedReadHalf;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    let l = UnixListener::bind(path)?;
    // the directory's group is the session user's (the init script)
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    Ok(l)
}

/// `uid`: the only user taken (the session user).
pub async fn serve(shared: Shared, l: UnixListener, uid: u32) {
    loop {
        let s = match l.accept().await {
            Ok((s, _)) => s,
            Err(e) => {
                eprintln!("taunus-linkd: local accept: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                continue;
            }
        };
        if !s.peer_cred().is_ok_and(|c| c.uid() == uid) {
            continue;
        }
        tokio::task::spawn_local(client(shared.clone(), s));
    }
}

async fn line(r: &mut BufReader<OwnedReadHalf>) -> Option<ToLink> {
    let mut l = Vec::new();
    let n = r.take(MAX_LINE as u64).read_until(b'\n', &mut l).await.ok()?;
    if n == 0 || l.last() != Some(&b'\n') {
        return None;
    }
    serde_json::from_slice(&l)
        .inspect_err(|e| eprintln!("taunus-linkd: a session program sent a bad line: {e}"))
        .ok()
}

/// The first line byte by byte: after `Transfer` the stream carries file bytes that must not be
/// read ahead.
async fn first_line(s: &mut UnixStream) -> Option<ToLink> {
    let mut l = Vec::new();
    while l.len() < 256 {
        let b = s.read_u8().await.ok()?;
        if b == b'\n' {
            return serde_json::from_slice(&l).ok();
        }
        l.push(b);
    }
    None
}

async fn client(shared: Shared, mut s: UnixStream) {
    let Some(first) = first_line(&mut s).await else { return };
    let kind = match first {
        ToLink::Transfer(conn) => {
            if let Some(waiting) =
                shared.transfers.lock().unwrap_or_else(|e| e.into_inner()).remove(&conn)
            {
                let _ = waiting.send(s);
            }
            return;
        }
        ToLink::Hello(kind) => kind,
        _ => return,
    };
    let (read, mut write) = s.into_split();
    let mut read = BufReader::new(read);
    let (tx, mut rx) = mpsc::channel::<FromLink>(QUEUE);
    if !shared.hub().attach(kind, tx.clone()) {
        eprintln!("taunus-linkd: a second {kind:?} was refused");
        return;
    }
    let writer = tokio::task::spawn_local(async move {
        while let Some(m) = rx.recv().await {
            let Ok(mut l) = serde_json::to_vec(&m) else { continue };
            l.push(b'\n');
            if write.write_all(&l).await.is_err() {
                break;
            }
        }
    });
    while let Some(m) = line(&mut read).await {
        let answer = shared.hub().local(kind, m, Instant::now());
        if let Some(a) = answer {
            let _ = tx.send(a).await;
        }
    }
    if kind != ClientKind::Settings {
        shared.hub().detach(kind);
    }
    writer.abort();
}
