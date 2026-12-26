//! The evdev side: find the profile's input devices, take them from everyone else and turn their
//! events into the protocol's.
use crate::{broadcast, Hub, TAG};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};
use taunus_device::Profile;
use taunus_system::hwd::{Combo, Event};
use taunus_system::log;

const EV_KEY: u16 = 1;
const EV_SW: u16 = 5;

/// /dev/input/eventN of the input device called `name`.
pub fn find(name: &str) -> Option<String> {
    let mut dirs: Vec<String> = std::fs::read_dir("/sys/class/input")
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|d| d.starts_with("input"))
        .collect();
    dirs.sort();
    dirs.into_iter().find_map(|d| {
        let n = std::fs::read_to_string(format!("/sys/class/input/{d}/name")).ok()?;
        (n.trim() == name).then_some(())?;
        let ev = std::fs::read_dir(format!("/sys/class/input/{d}"))
            .ok()?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|e| e.starts_with("event"))?;
        Some(format!("/dev/input/{ev}"))
    })
}

/// The switches' positions now (EVIOCGSW).
fn switches(f: &std::fs::File, codes: &[u16]) -> Option<Vec<bool>> {
    let mut sw = [0u8; 8];
    let req = (2u64 << 30) | ((sw.len() as u64) << 16) | (0x45 << 8) | 0x1b;
    if unsafe { libc::ioctl(f.as_raw_fd(), req as _, sw.as_mut_ptr()) } < 0 {
        return None;
    }
    Some(
        codes
            .iter()
            .map(|c| sw.get(*c as usize / 8).is_some_and(|b| b & (1 << (c % 8)) != 0))
            .collect(),
    )
}

/// Take the device's own buttons from everyone else (EVIOCGRAB): labwc binds the volume and power
/// keys of remotes and keyboards; without the grab these buttons would act twice (here and there).
fn grab(f: &std::fs::File, path: &str) {
    let req = (1u64 << 30) | (4u64 << 16) | (0x45 << 8) | 0x90;
    if unsafe { libc::ioctl(f.as_raw_fd(), req as _, 1 as libc::c_int) } < 0 {
        log(TAG, &format!("{path}: grab: {}", std::io::Error::last_os_error()));
    }
}

/// Hold an input device the profile says to ignore, so the compositor never sees its keys.
pub fn swallow(name: &str) {
    loop {
        if let Some(path) = find(name) {
            if let Ok(mut f) = std::fs::File::open(&path) {
                log(TAG, &format!("ignoring {name}: {path}"));
                grab(&f, &path);
                let mut buf = [0u8; 1024];
                while matches!(f.read(&mut buf), Ok(n) if n > 0) {}
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// The profile's codes of the switches and the power key.
struct Codes {
    mute: Option<u16>,
    cover: Option<u16>,
    power: Option<u16>,
}

/// Read the keys device until it goes away.
pub fn read_keys(p: &Profile, path: &str, hub: &Hub) {
    let k = &p.keys;
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => {
            log(TAG, &format!("{path}: {e}"));
            return;
        }
    };
    log(TAG, &format!("keys: {path}"));
    grab(&f, path);
    let codes = Codes {
        mute: k.mute_switch.map(|c| c.0),
        cover: k.camera_cover.map(|c| c.0),
        power: k.power.map(|c| c.0),
    };
    report_switches(&f, &codes, hub);
    let mut combo = match (k.volume_up, k.volume_down) {
        (Some(u), Some(d)) => Some(Combo::new(u.0, d.0)),
        _ => None,
    };
    let size = std::mem::size_of::<libc::input_event>();
    let mut buf = vec![0u8; size * 64];
    loop {
        if let Some(until) = combo.as_ref().and_then(Combo::deadline) {
            let ms = until.saturating_duration_since(Instant::now()).as_millis() as i32;
            let mut pfd = libc::pollfd { fd: f.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if unsafe { libc::poll(&mut pfd, 1, ms) } == 0 {
                if let Some(e) = combo.as_mut().and_then(|c| c.expire(Instant::now())) {
                    broadcast(hub, e);
                }
                continue;
            }
        }
        let n = match f.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        for chunk in buf[..n].chunks_exact(size) {
            let ev: libc::input_event =
                unsafe { std::ptr::read_unaligned(chunk.as_ptr() as *const _) };
            let e = decode(&ev, &codes, &mut combo);
            if let Some(e) = e {
                broadcast(hub, e);
            }
        }
    }
}

/// Where the switches are now: tell the clients what changed.
fn report_switches(f: &std::fs::File, codes: &Codes, hub: &Hub) {
    let sw: Vec<u16> = [codes.mute, codes.cover].into_iter().flatten().collect();
    let Some(now) = switches(f, &sw) else { return };
    let mut it = now.into_iter();
    let evs = [
        codes.mute.map(|_| Event::Mute(it.next().unwrap())),
        codes.cover.map(|_| Event::Cover(it.next().unwrap())),
    ];
    for e in evs.into_iter().flatten() {
        // only what changed (a client that connected earlier has the old state)
        let mut st = hub.lock().unwrap().state;
        if st.apply(e) {
            broadcast(hub, e);
        }
    }
}

/// What an input event means to the clients.
fn decode(ev: &libc::input_event, codes: &Codes, combo: &mut Option<Combo>) -> Option<Event> {
    match ev.type_ {
        EV_KEY if Some(ev.code) == codes.power && ev.value == 1 => Some(Event::Power),
        EV_KEY => combo
            .as_mut()
            .filter(|c| c.is_key(ev.code))
            .and_then(|c| c.key(ev.code, ev.value, Instant::now())),
        EV_SW if Some(ev.code) == codes.mute => Some(Event::Mute(ev.value != 0)),
        EV_SW if Some(ev.code) == codes.cover => Some(Event::Cover(ev.value != 0)),
        _ => None,
    }
}
