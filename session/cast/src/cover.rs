//! The phone's album art: AVRCP 1.6 cover art, BIP over OBEX. When the phone's player shows an
//! `ObexPort`, a session to it goes through obexd (org.bluez.obex, session bus; package
//! bluez-obexd); only while it is open does the phone put an `ImgHandle` into the track, and the
//! image of that handle is fetched into a file. All D-Bus waiting happens on this module's thread;
//! `art` answers at once from what it has.
use crate::phone::Phone;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const OBEX: &str = "org.bluez.obex";
/// a failed session is tried again after this long
const RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq)]
struct Want {
    address: String,
    port: u16,
    handle: String,
}

/// Fetched covers: (address, handle) -> file.
type Done = Arc<Mutex<HashMap<(String, String), PathBuf>>>;

pub struct Cover {
    tx: Sender<Option<Want>>,
    done: Done,
    last: Option<Want>,
}

fn dir() -> PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-cover")
}

impl Cover {
    /// `fetched` is called (on the cover thread) when a new cover is there.
    pub fn start(fetched: impl Fn() + Send + 'static) -> Cover {
        let (tx, rx) = mpsc::channel();
        let done = Done::default();
        let d = done.clone();
        std::thread::Builder::new()
            .name("cover".into())
            .spawn(move || run(rx, d, fetched))
            .expect("spawn cover");
        Cover { tx, done, last: None }
    }

    /// The cover file for the phone's track ("" none yet); asks for the session and the image as
    /// needed.
    pub fn art(&mut self, p: Option<&Phone>) -> String {
        let want = p.and_then(|p| {
            Some(Want {
                address: p.address.clone(),
                port: p.obex_port?,
                handle: p.img_handle.clone(),
            })
        });
        let want = want.filter(|w| !w.address.is_empty());
        if want != self.last {
            let _ = self.tx.send(want.clone());
            self.last = want.clone();
        }
        let Some(w) = want else { return String::new() };
        let done = self.done.lock().unwrap();
        done.get(&(w.address, w.handle))
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

struct Session {
    address: String,
    port: u16,
    path: OwnedObjectPath,
}

impl Session {
    fn is_for(&self, w: &Want) -> bool {
        self.address == w.address && self.port == w.port
    }
}

/// The cover thread's state.
#[derive(Default)]
struct Fetcher {
    conn: Option<Connection>,
    session: Option<Session>,
    /// the last session that did not open: address, port, when
    failed: Option<(String, u16, Instant)>,
}

impl Fetcher {
    /// Ends the session when it is not the one wanted. True when it did.
    fn close_unless(&mut self, want: Option<&Want>) -> bool {
        let Some(s) = self.session.take_if(|s| !want.is_some_and(|w| s.is_for(w))) else {
            return false;
        };
        if let Some(c) = &self.conn {
            let removed = c.call_method(
                Some(OBEX),
                "/org/bluez/obex",
                Some("org.bluez.obex.Client1"),
                "RemoveSession",
                &(&s.path,),
            );
            if let Err(e) = removed {
                eprintln!("taunus-castd: cover art: close session: {e}");
            }
        }
        true
    }

    /// Opens the session to the phone if there is none (not right after a failure).
    fn connect(&mut self, w: &Want) {
        let just_failed = self
            .failed
            .as_ref()
            .is_some_and(|(a, p, t)| *a == w.address && *p == w.port && t.elapsed() < RETRY);
        if self.session.is_some() || just_failed {
            return;
        }
        if self.conn.is_none() {
            self.conn = Connection::session()
                .map_err(|e| eprintln!("taunus-castd: cover art: session bus: {e}"))
                .ok();
        }
        let Some(c) = &self.conn else { return };
        match open(c, w) {
            Ok(path) => {
                eprintln!("taunus-castd: cover art: session to {} open", w.address);
                remove_covers();
                self.session = Some(Session { address: w.address.clone(), port: w.port, path });
            }
            Err(e) => {
                eprintln!("taunus-castd: cover art: {e}");
                self.failed = Some((w.address.clone(), w.port, Instant::now()));
            }
        }
    }
}

/// The covers of an earlier session.
fn remove_covers() {
    match std::fs::remove_dir_all(dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("taunus-castd: cover art: {}: {e}", dir().display());
        }
        _ => {}
    }
}

fn run(rx: Receiver<Option<Want>>, done: Done, fetched: impl Fn()) {
    let mut f = Fetcher::default();
    while let Ok(first) = rx.recv() {
        // only the newest wish counts
        let want = rx.try_iter().last().unwrap_or(first);
        if f.close_unless(want.as_ref()) {
            done.lock().unwrap().clear();
        }
        let Some(w) = want else { continue };
        f.connect(&w);
        let key = (w.address.clone(), w.handle.clone());
        if w.handle.is_empty() || done.lock().unwrap().contains_key(&key) {
            continue;
        }
        let (Some(c), Some(s)) = (&f.conn, &f.session) else { continue };
        match fetch(c, &s.path, &w.handle) {
            Ok(file) => {
                done.lock().unwrap().insert(key, file);
                fetched();
            }
            Err(e) => eprintln!("taunus-castd: cover art {}: {e}", w.handle),
        }
    }
}

fn open(c: &Connection, w: &Want) -> zbus::Result<OwnedObjectPath> {
    let mut args: HashMap<&str, Value> = HashMap::new();
    args.insert("Target", Value::from("bip-avrcp"));
    args.insert("PSM", Value::U16(w.port));
    let reply = c.call_method(
        Some(OBEX),
        "/org/bluez/obex",
        Some("org.bluez.obex.Client1"),
        "CreateSession",
        &(&w.address, args),
    )?;
    reply.body().deserialize()
}

/// The image of `handle` into a file of its own (the full image; the thumbnail if the phone refuses
/// that).
fn fetch(c: &Connection, session: &OwnedObjectPath, handle: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let file = dir().join(format!("{}.jpg", handle.replace(['/', '.'], "_")));
    let _ = std::fs::remove_file(&file);
    let target = file.to_string_lossy().into_owned();
    let image = Some("org.bluez.obex.Image1");
    let empty: HashMap<&str, Value> = HashMap::new();
    let reply = c
        .call_method(Some(OBEX), session, image, "Get", &(&target, handle, empty))
        .or_else(|_| c.call_method(Some(OBEX), session, image, "GetThumbnail", &(&target, handle)))
        .map_err(|e| e.to_string())?;
    let (transfer, _): (OwnedObjectPath, HashMap<String, OwnedValue>) =
        reply.body().deserialize().map_err(|e| e.to_string())?;
    wait(c, &transfer, file)
}

/// Waits for obexd's transfer into `file` to end.
fn wait(c: &Connection, transfer: &OwnedObjectPath, file: PathBuf) -> Result<PathBuf, String> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(100));
        let status = c
            .call_method(
                Some(OBEX),
                transfer,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.bluez.obex.Transfer1", "Status"),
            )
            .ok()
            .and_then(|r| r.body().deserialize::<OwnedValue>().ok())
            .and_then(|v| String::try_from(v).ok());
        match status.as_deref() {
            Some("error") => return Err("transfer failed".into()),
            // obexd drops the transfer when it ends
            Some("complete") | None => {
                let len = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
                return if len > 0 { Ok(file) } else { Err("no image".into()) };
            }
            _ => {}
        }
    }
    Err("timed out".into())
}
