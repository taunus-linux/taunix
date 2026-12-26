//! Where a tile's PNG comes from: the disk cache (~/.cache/taunus/tiles, fresh for 30 days) or
//! tile.openstreetmap.org.
use crate::mercator::Key;
use std::fs::Metadata;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const FRESH: Duration = Duration::from_secs(30 * 24 * 3600);

fn cache_root() -> PathBuf {
    taunus_core::paths::cache_dir().join("tiles")
}

fn path(z: u8, x: u32, y: u32) -> PathBuf {
    cache_root().join(z.to_string()).join(x.to_string()).join(format!("{y}.png"))
}

/// Time since the file was last written, if that can be told.
fn age(meta: io::Result<Metadata>) -> Option<Duration> {
    meta.and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok())
}

/// The PNG of `k`: cached if fresh, else from the server, else the stale copy. Fails with the
/// server's message only when there is no copy at all. Blocks.
pub fn load(k: Key) -> Result<Vec<u8>, String> {
    let p = path(k.z, k.x, k.y);
    let cached = std::fs::read(&p).ok();
    let fresh = age(std::fs::metadata(&p)).is_some_and(|age| age < FRESH);
    match cached {
        Some(b) if fresh => Ok(b),
        // stale: try again, else the old one
        old => match fetch(k.z, k.x, k.y, Duration::from_secs(15)) {
            Ok(b) => Ok(b),
            Err(e) => old.ok_or(e),
        },
    }
}

/// One tile from the server (also written to the cache; a failed write is only logged). Fails on
/// no connection, timeout, an HTTP error or a body over 1 MiB, with a message for the user.
pub fn fetch(z: u8, x: u32, y: u32, timeout: Duration) -> Result<Vec<u8>, String> {
    let ag: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(crate::USER_AGENT)
        .build()
        .into();
    let mut r = ag
        .get(format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"))
        .call()
        .map_err(|e| net_text(&e))?;
    let b = r.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| net_text(&e))?;
    let p = path(z, x, y);
    if let Err(e) = store(&p, &b) {
        eprintln!("taunus-map: cannot cache {}: {e}", p.display());
    }
    Ok(b)
}

fn store(p: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(p, bytes)
}

fn net_text(e: &ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(c) => format!("The map server answered {c}."),
        ureq::Error::Timeout(_) => "The map server did not answer in time.".into(),
        _ => "The map could not be loaded: no connection to the internet?".into(),
    }
}

/// Removes cached tiles older than 90 days (once per start).
pub fn trim_disk() {
    trim(&cache_root());
}

fn trim(dir: &Path) {
    // unreadable or missing directories: nothing to trim there
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            trim(&p);
            continue;
        }
        if age(e.metadata()).is_none_or(|a| a <= FRESH * 3) {
            continue;
        }
        if let Err(err) = std::fs::remove_file(&p) {
            eprintln!("taunus-map: cannot remove {}: {err}", p.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_write_failures_are_reported() {
        let dir = std::env::temp_dir().join(format!("taunus-map-store-{}", std::process::id()));
        let tile = dir.join("1/2/3.png");
        store(&tile, b"tile").unwrap();
        assert_eq!(std::fs::read(&tile).unwrap(), b"tile");
        // a file where a directory would have to be
        assert!(store(&tile.join("4.png"), b"tile").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "needs the internet"]
    fn live_tile() {
        let b = fetch(0, 0, 0, Duration::from_secs(10)).unwrap();
        assert_eq!(crate::decode::decode(&b).unwrap().width(), 256);
    }
}
