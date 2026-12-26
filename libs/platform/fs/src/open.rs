//! "Show this folder": handed to the Files that runs already, over its socket.
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn socket() -> PathBuf {
    PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into()))
        .join("taunus-files.sock")
}

/// True when a running Files took it. Otherwise start `taunus-files <folder>`.
pub fn hand(folder: &Path) -> bool {
    hand_to(&socket(), folder)
}

fn hand_to(socket: &Path, folder: &Path) -> bool {
    UnixStream::connect(socket)
        .and_then(|mut s| s.write_all(folder.as_os_str().as_encoded_bytes()))
        .is_ok()
}

/// Files' side: `show` runs for every folder asked for, on a thread of its own.
pub fn listen(show: impl Fn(PathBuf) + Send + 'static) {
    listen_at(&socket(), show)
}

fn listen_at(socket: &Path, show: impl Fn(PathBuf) + Send + 'static) {
    // left by one that was ended
    let _ = std::fs::remove_file(socket);
    let listener = match UnixListener::bind(socket) {
        Ok(l) => l,
        Err(e) => return eprintln!("files socket: {e}"),
    };
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            match conn.and_then(asked) {
                Ok(Some(folder)) => show(folder),
                Ok(None) => {}
                Err(e) => eprintln!("files socket: {e}"),
            }
        }
    });
}

/// The folder one connection asks for; None when it says nothing.
fn asked(conn: UnixStream) -> std::io::Result<Option<PathBuf>> {
    // one that never ends its message must not hold up the next
    conn.set_read_timeout(Some(Duration::from_secs(1)))?;
    let mut text = String::new();
    conn.take(4096).read_to_string(&mut text)?;
    Ok((!text.is_empty()).then(|| PathBuf::from(text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_handed_over() {
        let d = std::env::temp_dir().join(format!("taunus-open-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let socket = d.join("s");
        assert!(!hand_to(&socket, Path::new("/home")));
        let (tx, rx) = std::sync::mpsc::channel();
        listen_at(&socket, move |p| tx.send(p).unwrap());
        assert!(hand_to(&socket, Path::new("/home/pad/Pictures")));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            PathBuf::from("/home/pad/Pictures")
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn an_unreadable_message_is_an_error() {
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(b"/home/\xff").unwrap();
        drop(a);
        assert!(asked(b).is_err());
    }
}
