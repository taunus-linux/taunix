//! `tdt layout`, device side: ask every Slint app of the session for the markup of its visible
//! windows. Each app (taunus-devtools) listens on
//! `$XDG_RUNTIME_DIR/taunus-devtools/<app>.<pid>.sock`.
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn socket_dir() -> PathBuf {
    let run = std::env::var("XDG_RUNTIME_DIR")
        .unwrap_or_else(|_| format!("/run/user/{}", unsafe { libc::getuid() }));
    Path::new(&run).join("taunus-devtools")
}

/// `<app>.<pid>.sock` -> (app, pid)
pub fn parse_name(name: &str) -> Option<(&str, u32)> {
    let stem = name.strip_suffix(".sock")?;
    let (app, pid) = stem.rsplit_once('.')?;
    Some((app, pid.parse().ok()?))
}

fn ask(path: &Path) -> std::io::Result<String> {
    let mut s = UnixStream::connect(path)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.write_all(b"dump\n")?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}

/// Markup of every app whose name contains `filter` (all when empty). Sockets of apps that are gone
/// are removed on the way.
pub fn collect(filter: &str) -> Result<String, String> {
    let dir = socket_dir();
    let mut socks: Vec<(String, u32, PathBuf)> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e} (no Slint app with developer tools running)", dir.display()))?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let (app, pid) = parse_name(&name)?;
            Some((app.to_string(), pid, e.path()))
        })
        .collect();
    // the shell first: its windows lie over the apps
    socks.sort_by_key(|(app, pid, _)| (app != "taunus-shell", *pid));
    let mut out = String::new();
    for (app, pid, path) in socks {
        if !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        if !filter.is_empty() && !app.contains(filter) {
            continue;
        }
        match ask(&path) {
            Ok(text) => out += &text,
            Err(e) => out += &format!("// {app} (pid {pid}): {e}\n"),
        }
    }
    if out.is_empty() {
        return Err(if filter.is_empty() {
            "no Slint app answered".into()
        } else {
            format!("no app matches `{filter}`")
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_names() {
        assert_eq!(parse_name("taunus-shell.1503.sock"), Some(("taunus-shell", 1503)));
        assert_eq!(parse_name("taunus-settings.x.sock"), None);
        assert_eq!(parse_name("other"), None);
    }
}
