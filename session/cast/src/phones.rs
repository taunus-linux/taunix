//! The phone playing here: watches BlueZ, keeps one volume (volume.rs) and tells the shell what plays, over
//! `$XDG_RUNTIME_DIR/taunus-cast.sock` (JSON lines, mode 0600).
//!
//! To clients: `{"phone": {device, title, artist, album, duration, position (ms), status, controls}}` or
//! `{"phone": null}` on every change, and `{"volume": 0.54}` when the phone moved the speaker's level.
//! From clients: `{"control": "play"|"pause"|"next"|"previous"}`, and `{"volume": 0.54}` when the speaker's level was
//! set here (the shell's slider and keys): the phone follows at once. Other changes are found by polling.
use crate::phone::{self, Phone};
use crate::volume::{Act, Sync};
use crate::{bluez, cover, pwnode};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use taunus_core::hw;
use zbus::blocking::Connection;

enum Ev {
    Changed,
    Client(UnixStream),
    Line(String),
}

pub fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-cast.sock")
}

/// Runs on its own thread for as long as the program runs (reconnects to the bus when it fails).
pub fn start() {
    let (tx, rx) = mpsc::channel();
    serve(tx.clone());
    std::thread::Builder::new()
        .name("phones".into())
        .spawn(move || {
            let t = tx.clone();
            let mut w = Worker {
                cover: Some(cover::Cover::start(move || drop(t.send(Ev::Changed)))),
                ..Default::default()
            };
            loop {
                if let Err(e) = w.run(&tx, &rx) {
                    eprintln!("taunus-castd: bluetooth: {e}");
                }
                w.set(None);
                std::thread::sleep(Duration::from_secs(5));
            }
        })
        .expect("spawn phones");
}

fn serve(tx: Sender<Ev>) {
    let path = socket();
    let _ = std::fs::remove_file(&path);
    let l = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("taunus-castd: {}: {e}", path.display());
            return;
        }
    };
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            // a client that stops reading is dropped (its write fails) instead of stopping us
            let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
            if let Ok(r) = s.try_clone() {
                let tx = tx.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(r).lines().map_while(Result::ok) {
                        if tx.send(Ev::Line(line)).is_err() {
                            break;
                        }
                    }
                });
            }
            if tx.send(Ev::Client(s)).is_err() {
                break;
            }
        }
    });
}

#[derive(Default)]
struct Worker {
    phone: Option<Phone>,
    sync: Sync,
    clients: Vec<UnixStream>,
    /// the transport whose PipeWire node was set to full (pwnode.rs)
    full: Option<String>,
    /// the shell told the level: wpctl may still read the old one until then
    told: Option<Instant>,
    /// the album art (cover.rs)
    cover: Option<cover::Cover>,
}

impl Worker {
    fn run(&mut self, tx: &Sender<Ev>, rx: &mpsc::Receiver<Ev>) -> zbus::Result<()> {
        let c = Connection::system()?;
        let t = tx.clone();
        bluez::watch(&c, move || t.send(Ev::Changed).is_ok())?;
        self.refresh(&c)?;
        let mut pending = false;
        loop {
            // a phone here: look at the speaker's level now and then (the shell tells its own changes); BlueZ's
            // bursts of signals: one read
            let wait = if pending {
                Duration::from_millis(40)
            } else if self.phone.is_some() {
                Duration::from_secs(1)
            } else {
                Duration::from_secs(3600)
            };
            match rx.recv_timeout(wait) {
                Ok(Ev::Changed) => pending = true,
                Ok(Ev::Client(mut s)) => {
                    if s.write_all(
                        line(serde_json::json!({ "phone": self.phone.as_ref().map(Phone::json) }))
                            .as_bytes(),
                    )
                    .is_ok()
                    {
                        self.clients.push(s);
                    }
                }
                Ok(Ev::Line(l)) => self.command(&c, &l),
                Err(RecvTimeoutError::Timeout) if pending => {
                    pending = false;
                    self.refresh(&c)?;
                }
                Err(RecvTimeoutError::Timeout) => self.poll_speaker(&c),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }

    fn send(&mut self, v: serde_json::Value) {
        let l = line(v);
        self.clients.retain_mut(|s| s.write_all(l.as_bytes()).is_ok());
    }

    fn set(&mut self, p: Option<Phone>) {
        let was = self.phone.as_ref().map(|p| (&p.transport, &p.device, &p.codec));
        let now = p.as_ref().map(|p| (&p.transport, &p.device, &p.codec));
        if was != now {
            match &p {
                Some(p) => eprintln!("taunus-castd: phone {} plays here ({})", p.device, p.codec),
                None => eprintln!("taunus-castd: no phone"),
            }
        }
        // the volume goes on its own (the shell knows the speaker's level)
        let shown = |p: &Option<Phone>| p.as_ref().map(Phone::json);
        if shown(&self.phone) != shown(&p) {
            self.send(serde_json::json!({ "phone": shown(&p) }));
        }
        self.phone = p;
    }

    fn refresh(&mut self, c: &Connection) -> zbus::Result<()> {
        let mut p = phone::find(&bluez::snapshot(c)?);
        if let Some(cv) = &mut self.cover {
            let art = cv.art(p.as_ref());
            if let Some(p) = &mut p {
                p.art = art;
            }
        }
        // while the level is being set here, the phone's answers lag behind it: not news
        let busy = self.told.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        let phone_volume = p.as_ref().and_then(|p| p.volume).filter(|_| !busy);
        let act = self.sync.transport(
            p.as_ref().map(|p| p.transport.as_str()),
            phone_volume,
            hw::volume_get,
        );
        self.act(c, &p, act);
        // the stream itself at full: the speaker is the one level (wireplumber may have kept another)
        match &p {
            Some(p) if p.playing() && self.full.as_ref() != Some(&p.transport) => {
                if pwnode::bluetooth_input_full() {
                    self.full = Some(p.transport.clone());
                }
            }
            None => self.full = None,
            _ => {}
        }
        self.set(p);
        Ok(())
    }

    fn poll_speaker(&mut self, c: &Connection) {
        if self.told.is_some_and(|t| t.elapsed() < Duration::from_millis(1500)) {
            return;
        }
        let act = self.sync.speaker(hw::volume_get());
        let p = self.phone.clone();
        self.act(c, &p, act);
    }

    fn act(&mut self, c: &Connection, p: &Option<Phone>, act: Option<Act>) {
        match (act, p) {
            (Some(Act::Phone(v)), Some(p)) => {
                let r = bluez::set_volume(c, &p.transport, v);
                if let Err(e) = &r {
                    eprintln!("taunus-castd: phone volume: {e}");
                }
                self.sync.written(r.is_ok());
            }
            (Some(Act::Speaker(v)), _) => {
                hw::volume_set(v);
                self.send(serde_json::json!({ "volume": v }));
            }
            _ => {}
        }
    }

    fn command(&mut self, c: &Connection, l: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(l) else { return };
        if let Some(level) = v["volume"].as_f64() {
            self.told = Some(Instant::now());
            let act = self.sync.speaker(level as f32);
            let p = self.phone.clone();
            self.act(c, &p, act);
            return;
        }
        let (Some(what), Some(player)) =
            (v["control"].as_str(), self.phone.as_ref().and_then(|p| p.player.clone()))
        else {
            return;
        };
        if let Err(e) = bluez::control(c, &player, what) {
            eprintln!("taunus-castd: {what}: {e}");
        }
    }
}

fn line(v: serde_json::Value) -> String {
    format!("{v}\n")
}
