//! Windowless remote control: this computer's mouse and keyboard are read straight from /dev/input,
//! grabbed (so the PC stops reacting) and forwarded to the device. Needs read access to
//! /dev/input/event* (group `input`). Ctrl+Alt+Esc hands the devices back to the PC and takes them
//! again.
use super::client::Sender;
use super::command::Command;
use super::forwarder::{Forwarder, BTN_LEFT, EV_KEY, EV_REL, REL_X, REL_Y};
use super::layout::host_layout;
use crate::proto::{read_frame, Kind};
use std::fs::{self, File};
use std::io::Read;
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

const KEY_A: usize = 30;

const EVIOCGRAB: u64 = 0x4004_4590;
/// EVIOCGBIT(ev, len): read the bitmask of event codes the device can send.
fn eviocgbit(ev: u16, len: u64) -> u64 {
    (2 << 30) | (len << 16) | ((b'E' as u64) << 8) | (0x20 + ev as u64)
}

struct Dev {
    file: File,
    name: String,
}

fn bits(file: &File, ev: u16, bytes: usize) -> Vec<u8> {
    let mut buf = vec![0u8; bytes];
    unsafe { libc::ioctl(file.as_raw_fd(), eviocgbit(ev, bytes as u64) as _, buf.as_mut_ptr()) };
    buf
}

fn bit(mask: &[u8], n: usize) -> bool {
    mask.get(n / 8).is_some_and(|b| b >> (n % 8) & 1 == 1)
}

/// Keyboards (have the letter A) and mice (relative X/Y plus a button) among /dev/input/event*.
fn find_devices() -> Result<Vec<Dev>, String> {
    let mut found = Vec::new();
    let mut denied = false;
    let mut names: Vec<_> =
        fs::read_dir("/dev/input").map_err(|e| format!("/dev/input: {e}"))?.flatten().collect();
    names.sort_by_key(|e| e.file_name());
    for e in names.into_iter().filter(|e| e.file_name().to_string_lossy().starts_with("event")) {
        let file =
            match fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(e.path()) {
                Ok(f) => f,
                Err(err) => {
                    denied |= err.kind() == std::io::ErrorKind::PermissionDenied;
                    continue;
                }
            };
        let types = bits(&file, 0, 4);
        let keys = bits(&file, EV_KEY, 96);
        let rel = bits(&file, EV_REL, 2);
        let keyboard = bit(&types, EV_KEY as usize) && bit(&keys, KEY_A);
        let mouse =
            bit(&rel, REL_X as usize) && bit(&rel, REL_Y as usize) && bit(&keys, BTN_LEFT as usize);
        if keyboard || mouse {
            let name = fs::read_to_string(format!(
                "/sys/class/input/{}/device/name",
                e.file_name().to_string_lossy()
            ))
            .unwrap_or_default()
            .trim()
            .to_string();
            found.push(Dev { file, name });
        }
    }
    if found.is_empty() {
        return Err(if denied {
            "cannot read /dev/input/event*: add yourself to the `input` group (and log in again), \
             or use `tdt mirror`"
                .into()
        } else {
            "no keyboard or mouse found in /dev/input".into()
        });
    }
    Ok(found)
}

fn set_grab(devs: &[Dev], on: bool) {
    for d in devs {
        unsafe { libc::ioctl(d.file.as_raw_fd(), EVIOCGRAB as _, on as libc::c_int) };
    }
}

pub fn run(stream: TcpStream, layout: Option<&str>) -> Result<(), String> {
    let devs = find_devices()?;
    let tx = Sender::new(stream.try_clone().map_err(|e| e.to_string())?);
    let (l, v) = host_layout(layout);
    tx.start().and_then(|_| tx.send(&Command::Layout(l, v))).map_err(|e| e.to_string())?;

    let ended = Arc::new(AtomicBool::new(false));
    {
        let ended = ended.clone();
        let mut stream = stream;
        thread::spawn(move || {
            loop {
                match read_frame(&mut stream) {
                    Ok((Kind::Err, m)) => eprint!("tdt: device: {}", String::from_utf8_lossy(&m)),
                    Ok((Kind::Exit, _)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            ended.store(true, Ordering::Relaxed);
        });
    }

    eprintln!("tdt: controlling the device with:");
    for d in &devs {
        eprintln!("  {}", d.name);
    }
    eprintln!(
        "tdt: Ctrl+Alt+Esc gives mouse and keyboard back to this computer / takes them again; \
         Ctrl+C quits"
    );
    let mut f = Forwarder::grabbing();
    set_grab(&devs, true);

    let mut fds: Vec<libc::pollfd> = devs
        .iter()
        .map(|d| libc::pollfd { fd: d.file.as_raw_fd(), events: libc::POLLIN, revents: 0 })
        .collect();
    let mut buf = [0u8; std::mem::size_of::<libc::input_event>() * 64];
    while !ended.load(Ordering::Relaxed) {
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 200) } <= 0 {
            continue;
        }
        for (i, p) in fds.iter().enumerate() {
            if p.revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) == 0 {
                continue;
            }
            let n = match (&devs[i].file).read(&mut buf) {
                Ok(0) | Err(_) => {
                    if p.revents & (libc::POLLERR | libc::POLLHUP) != 0 {
                        return Err(format!("{} went away", devs[i].name));
                    }
                    continue;
                }
                Ok(n) => n,
            };
            for chunk in buf[..n].chunks_exact(std::mem::size_of::<libc::input_event>()) {
                let ev: libc::input_event =
                    unsafe { std::ptr::read_unaligned(chunk.as_ptr().cast()) };
                let (cmds, toggle) = f.event(ev.type_, ev.code, ev.value);
                for c in cmds {
                    if tx.send(&c).is_err() {
                        return Err("connection lost".into());
                    }
                }
                if toggle {
                    f.grabbed = !f.grabbed;
                    set_grab(&devs, f.grabbed);
                    for c in f.release_all() {
                        let _ = tx.send(&c);
                    }
                    eprintln!(
                        "tdt: {}",
                        if f.grabbed {
                            "controlling the device"
                        } else {
                            "mouse and keyboard are back on this computer"
                        }
                    );
                }
            }
        }
    }
    set_grab(&devs, false);
    tx.close();
    Ok(())
}
