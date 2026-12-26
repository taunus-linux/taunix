//! taunus-hwd (root, OpenRC): the device's buttons and switches (the profile's [keys]) as lines on
//! /run/taunus-hwd.sock, so the session needs no access to /dev/input; poweroff/reboot and the experimental
//! refresh rate for the session user;
//! the speaker's first volume (the profile's audio.initial_volume, when the driver left it at 0).
//! Protocol: taunus_system::hwd.
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use taunus_device::Profile;
use taunus_system::hwd::{may_power, Combo, Event, Request, State, SOCKET};
use taunus_system::{log, refresh};

const TAG: &str = "taunus-hwd";
const EV_KEY: u16 = 1;
const EV_SW: u16 = 5;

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

fn peer_uid(s: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let r = unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    (r == 0).then_some(cred.uid)
}

fn serve(hub: Hub, profile: &'static Profile) {
    let _ = std::fs::remove_file(SOCKET);
    let l = match UnixListener::bind(SOCKET) {
        Ok(l) => l,
        Err(e) => {
            log(TAG, &format!("{SOCKET}: {e}"));
            std::process::exit(1)
        }
    };
    // anyone may listen; only root and the session user may power off (checked per request)
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o666));
    let session = taunus_system::user(taunus_system::SESSION_USER).map(|u| u.0);
    for c in l.incoming().flatten() {
        let _ = c.set_write_timeout(Some(Duration::from_secs(1)));
        let Ok(w) = c.try_clone() else { continue };
        {
            let mut h = hub.lock().unwrap();
            if (&w).write_all(h.state.line().as_bytes()).is_err() {
                continue;
            }
            h.clients.push(w);
        }
        let uid = peer_uid(&c);
        let hub = hub.clone();
        std::thread::spawn(move || requests(c, uid, session, hub, profile));
    }
}

fn requests(
    c: UnixStream,
    uid: Option<u32>,
    session: Option<u32>,
    hub: Hub,
    profile: &'static Profile,
) {
    for line in BufReader::new(&c).lines() {
        let Ok(line) = line else { break };
        let reply = match Request::parse(&line) {
            None => "error unknown request".to_string(),
            Some(_) if !uid.is_some_and(|u| may_power(u, session)) => "error not allowed".into(),
            Some(Request::Refresh(hz)) => {
                log(TAG, &format!("refresh {hz} (uid {})", uid.unwrap_or(u32::MAX)));
                // without the lock: the kernel waits for frames, seconds at the lowest rates
                match refresh::set(profile.display.refresh.as_ref(), hz) {
                    Ok(()) => "ok".into(),
                    Err(why) => {
                        log(TAG, &why);
                        format!("error {why}")
                    }
                }
            }
            Some(Request::RebootRecovery) => {
                log(TAG, &format!("reboot recovery (uid {})", uid.unwrap_or(u32::MAX)));
                {
                    let _h = hub.lock().unwrap();
                    let _ = (&c).write_all(b"ok\n");
                }
                std::thread::sleep(Duration::from_millis(200));
                taunus_system::power::reboot_to("recovery");
            }
            Some(r) => {
                log(TAG, &format!("{} (uid {})", r.word(), uid.unwrap_or(u32::MAX)));
                // the answer first, under the lock so it does not cut into an event line
                {
                    let _h = hub.lock().unwrap();
                    let _ = (&c).write_all(b"ok\n");
                }
                let ok = std::process::Command::new(format!("/sbin/{}", r.word()))
                    .status()
                    .is_ok_and(|s| s.success());
                if !ok {
                    log(TAG, &format!("/sbin/{} failed", r.word()));
                }
                continue;
            }
        };
        let _h = hub.lock().unwrap();
        if (&c).write_all(format!("{reply}\n").as_bytes()).is_err() {
            break;
        }
    }
}

/// /dev/input/eventN of the input device called `name`.
fn find_input(name: &str) -> Option<String> {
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

/// Take the device's own buttons from everyone else (EVIOCGRAB): labwc binds the volume and power keys of
/// remotes and keyboards; without the grab these buttons would act twice (here and there).
fn grab(f: &std::fs::File, path: &str) {
    let req = (1u64 << 30) | (4u64 << 16) | (0x45 << 8) | 0x90;
    if unsafe { libc::ioctl(f.as_raw_fd(), req as _, 1 as libc::c_int) } < 0 {
        log(TAG, &format!("{path}: grab: {}", std::io::Error::last_os_error()));
    }
}

/// Hold an input device the profile says to ignore, so the compositor never sees its keys.
fn swallow(name: &str) {
    loop {
        if let Some(path) = find_input(name) {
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

/// Read the keys device until it goes away.
fn keys(p: &Profile, path: &str, hub: &Hub) {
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
    let mute = k.mute_switch.map(|c| c.0);
    let cover = k.camera_cover.map(|c| c.0);
    let power = k.power.map(|c| c.0);
    let sw: Vec<u16> = [mute, cover].into_iter().flatten().collect();
    if let Some(now) = switches(&f, &sw) {
        let mut it = now.into_iter();
        let evs = [
            mute.map(|_| Event::Mute(it.next().unwrap())),
            cover.map(|_| Event::Cover(it.next().unwrap())),
        ];
        for e in evs.into_iter().flatten() {
            // only what changed (a client that connected earlier has the old state)
            let mut st = hub.lock().unwrap().state;
            if st.apply(e) {
                broadcast(hub, e);
            }
        }
    }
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
            let e = match ev.type_ {
                EV_KEY if Some(ev.code) == power && ev.value == 1 => Some(Event::Power),
                EV_KEY => combo
                    .as_mut()
                    .filter(|c| c.is_key(ev.code))
                    .and_then(|c| c.key(ev.code, ev.value, Instant::now())),
                EV_SW if Some(ev.code) == mute => Some(Event::Mute(ev.value != 0)),
                EV_SW if Some(ev.code) == cover => Some(Event::Cover(ev.value != 0)),
                _ => None,
            };
            if let Some(e) = e {
                broadcast(hub, e);
            }
        }
    }
}

/// The driver starts the speaker at 0: set the profile's volume once per boot (only then: after that it is the
/// user's). amixer, not ALSA bindings: it runs once.
fn initial_volume(p: &Profile) {
    let Some(a) = &p.audio else { return };
    let (Some(v), control) = (a.initial_volume, a.volume_control.as_deref().unwrap_or("Master"))
    else {
        return;
    };
    let marker = std::path::Path::new("/run/taunus-hwd.volume");
    if marker.exists() {
        return;
    }
    for _ in 0..30 {
        if std::path::Path::new("/proc/asound").join(&a.card).exists() {
            let out = std::process::Command::new("amixer")
                .args(["-c", &a.card, "sget", control])
                .output();
            let Some(out) = out.ok().filter(|o| o.status.success()) else { break };
            let now = taunus_system::hwd::amixer_percents(&String::from_utf8_lossy(&out.stdout));
            if taunus_system::hwd::needs_initial_volume(&now) {
                log(TAG, &format!("{} {control}: {v}%", a.card));
                let _ = std::process::Command::new("amixer")
                    .args(["-q", "-c", &a.card, "-M", "sset", control, &format!("{v}%")])
                    .status();
            }
            let _ = std::fs::write(marker, "");
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    log(TAG, &format!("{}: no such sound card or no {control} control", a.card));
}

fn main() {
    let p = taunus_system::profile(TAG);
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let hub: Hub = Arc::default();
    std::thread::spawn(move || initial_volume(p));
    let h = hub.clone();
    std::thread::spawn(move || serve(h, p));
    for name in &p.keys.ignore {
        std::thread::spawn(move || swallow(name));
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
        match find_input(name) {
            Some(path) => {
                said = false;
                keys(p, &path, &hub);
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
