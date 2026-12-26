//! taunus-hwd (root, OpenRC): the device's buttons and switches (the profile's [keys]) as lines on
//! /run/taunus-hwd.sock, so the session needs no access to /dev/input; poweroff/reboot and the
//! experimental refresh rate for the session user; the speaker's first volume (the profile's
//! audio.initial_volume, when the driver left it at 0). Protocol: taunus_system::hwd.
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use taunus_system::hwd::{Event, State};
use taunus_system::log;

#[path = "taunus-hwd/input.rs"]
mod input;
#[path = "taunus-hwd/server.rs"]
mod server;
#[path = "taunus-hwd/volume.rs"]
mod volume;

const TAG: &str = "taunus-hwd";

#[derive(Default)]
struct Shared {
    state: State,
    clients: Vec<UnixStream>,
}

type Hub = Arc<Mutex<Shared>>;

fn broadcast(hub: &Hub, e: Event) {
    let mut h = hub.lock().unwrap();
    h.state.apply(e);
    let line = e.line();
    h.clients.retain(|c| (&*c).write_all(line.as_bytes()).is_ok());
}

fn main() {
    let p = taunus_system::profile(TAG);
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let hub: Hub = Arc::default();
    std::thread::spawn(move || volume::set_initial(p));
    let h = hub.clone();
    std::thread::spawn(move || server::serve(h, p));
    for name in &p.keys.ignore {
        std::thread::spawn(move || input::swallow(name));
    }
    let Some(name) = p.keys.device.as_deref() else {
        log(TAG, "the device profile names no keys device");
        loop {
            std::thread::park();
        }
    };
    // the device may come late or go away (module reload): look again every 2 s
    let mut said = false;
    loop {
        match input::find(name) {
            Some(path) => {
                said = false;
                input::read_keys(p, &path, &hub);
            }
            None if !said => {
                log(TAG, &format!("no input device {name:?} yet"));
                said = true;
            }
            None => {}
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}
