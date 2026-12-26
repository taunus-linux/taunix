//! Runs the listeners the hub wants.
use crate::conn::{self, Shared};
use crate::hub::Wanted;
use crate::{discover, l2cap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use taunus_companion_proto::{discovery, Link};
use tokio::net::TcpListener;
use tokio::task::{spawn_local, JoinHandle};

/// Sockets at once, handshakes included (the hub has its own limits after the hello).
const MAX_SOCKETS: usize = 24;

fn spawn<S>(shared: &Shared, open: &Arc<AtomicUsize>, io: S, link: Link)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + 'static,
{
    if open.fetch_add(1, Ordering::SeqCst) >= MAX_SOCKETS {
        open.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    let (shared, open) = (shared.clone(), open.clone());
    spawn_local(async move {
        conn::run(shared, io, link).await;
        open.fetch_sub(1, Ordering::SeqCst);
    });
}

async fn tcp(shared: Shared, open: Arc<AtomicUsize>) {
    let l = loop {
        // IPv6 any also takes IPv4 (the kernel's default)
        match TcpListener::bind(("::", discovery::TCP_PORT)).await {
            Ok(l) => break l,
            Err(e) => eprintln!("taunus-linkd: TCP {}: {e}", discovery::TCP_PORT),
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    };
    loop {
        match l.accept().await {
            Ok((s, _)) => {
                let _ = s.set_nodelay(true);
                spawn(&shared, &open, s, Link::Wifi);
            }
            Err(e) => {
                eprintln!("taunus-linkd: TCP accept: {e}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
}

async fn bluetooth(shared: Shared, open: Arc<AtomicUsize>, name: String) {
    loop {
        match l2cap::Listener::bind() {
            Ok(l) => {
                eprintln!("taunus-linkd: Bluetooth LE: listening on PSM {}", l.psm);
                let _advert = discover::advertise(name.clone(), l.psm);
                loop {
                    match l.accept().await {
                        Ok(s) => spawn(&shared, &open, s, Link::Bluetooth),
                        Err(e) => {
                            eprintln!("taunus-linkd: Bluetooth accept: {e}");
                            break;
                        }
                    }
                }
            }
            // no adapter, or the kernel will not
            Err(e) => eprintln!("taunus-linkd: Bluetooth LE: {e}"),
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

/// `name`: what the advertisements carry.
pub async fn run(shared: Shared, name: String) {
    let mut wanted = shared.hub().wanted();
    let open = Arc::new(AtomicUsize::new(0));
    let mut ble: Option<JoinHandle<()>> = None;
    let mut wifi: Option<(JoinHandle<()>, discover::Guard)> = None;
    loop {
        let w: Wanted = *wanted.borrow_and_update();
        match (w.bluetooth, &ble) {
            (true, None) => {
                ble = Some(spawn_local(bluetooth(shared.clone(), open.clone(), name.clone())))
            }
            (false, Some(t)) => {
                t.abort();
                ble = None;
            }
            _ => {}
        }
        match (w.wifi, &wifi) {
            (true, None) => {
                wifi = Some((
                    spawn_local(tcp(shared.clone(), open.clone())),
                    discover::publish(name.clone()),
                ))
            }
            (false, Some((t, _))) => {
                t.abort();
                wifi = None;
            }
            _ => {}
        }
        if wanted.changed().await.is_err() {
            return;
        }
    }
}
