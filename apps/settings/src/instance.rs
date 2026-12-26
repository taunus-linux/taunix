//! One Settings window: a second `taunus-settings <page>` hands the page to the running one and
//! exits (the shell starts it with a page name to open e.g. Wi-Fi from the privacy strip).
//! The shell also sends `@volume <0..1>` when a volume button is pressed while Settings is in
//! front: the answer is `1` when the Sound page is open and shows the new volume (no banner needed
//! then).
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

use crate::report::report;
use taunus_core::settings_ipc::socket;

const PAGES: [&str; 14] = [
    "wifi",
    "bt",
    "display",
    "sound",
    "keyboard",
    "security",
    "power",
    "about",
    "developer",
    "accounts",
    "casting",
    "location",
    "assistant",
    "phones",
];

/// Pages by the names the shell and the command line use.
pub fn page_number(name: &str) -> Option<i32> {
    PAGES.iter().position(|p| *p == name).map(|i| i as i32)
}

pub fn page_name(n: i32) -> &'static str {
    PAGES.get(n as usize).copied().unwrap_or("")
}

pub enum Claim {
    /// another instance has the page now: exit
    Handed,
    /// this is the instance; requests arrive on the receiver
    Mine(std::sync::mpsc::Receiver<Msg>),
}

pub enum Msg {
    Page(String),
    /// the volume buttons changed the volume; answer whether the Sound page shows it
    Volume(f32, std::sync::mpsc::Sender<bool>),
}

pub fn claim(page: &str) -> Claim {
    if let Ok(mut s) = UnixStream::connect(socket()) {
        if s.write_all(page.as_bytes()).is_ok() {
            return Claim::Handed;
        }
    }
    let _ = std::fs::remove_file(socket());
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(listener) = report("instance socket", UnixListener::bind(socket())) {
        std::thread::spawn(move || {
            for mut conn in listener.incoming().flatten() {
                let _ = conn.set_read_timeout(Some(std::time::Duration::from_secs(1)));
                let mut text = String::new();
                if (&conn).take(64).read_to_string(&mut text).is_err() {
                    continue;
                }
                if let Some(v) =
                    text.strip_prefix("@volume ").and_then(|v| v.trim().parse::<f32>().ok())
                {
                    let (rtx, rrx) = std::sync::mpsc::channel();
                    if tx.send(Msg::Volume(v, rtx)).is_err() {
                        break;
                    }
                    let shown =
                        rrx.recv_timeout(std::time::Duration::from_millis(250)).unwrap_or(false);
                    report("volume answer", conn.write_all(if shown { b"1" } else { b"0" }));
                } else if tx.send(Msg::Page(text)).is_err() {
                    break;
                }
            }
        });
    }
    Claim::Mine(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_names() {
        assert_eq!(page_number("display"), Some(2));
        assert_eq!(page_number("developer"), Some(8));
        assert_eq!(page_number("nope"), None);
    }
}
