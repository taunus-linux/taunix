//! Windowless remote control: this computer's mouse and keyboard are read straight from /dev/input,
//! grabbed (so the PC stops reacting) and forwarded to the device. Needs read access to /dev/input/event*
//! (group `input`). Ctrl+Alt+Esc hands the devices back to the PC and takes them again.
use super::client::Sender;
use super::command::Command;
use super::layout::host_layout;
use crate::proto::{read_frame, Kind};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const KEY_ESC: u16 = 1;
const KEY_LEFTCTRL: u16 = 29;
const KEY_A: usize = 30;
const KEY_LEFTALT: u16 = 56;
const BTN_LEFT: u16 = 0x110;
const BTN_LAST: u16 = 0x117;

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
            "cannot read /dev/input/event*: add yourself to the `input` group (and log in again), or use `tdt mirror`".into()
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

/// What the grabbed devices have done so far, as commands for the Show.
#[derive(Default)]
struct Forwarder {
    grabbed: bool,
    down: BTreeSet<u16>,
    sent_keys: BTreeSet<u16>,
    sent_buttons: BTreeSet<u16>,
    dx: i32,
    dy: i32,
}

impl Forwarder {
    /// One input event; returns the commands to send and whether the grab should be toggled.
    fn event(&mut self, kind: u16, code: u16, value: i32) -> (Vec<Command>, bool) {
        let mut out = Vec::new();
        match kind {
            EV_KEY if value != 2 => {
                let on = value != 0;
                if on {
                    self.down.insert(code);
                } else {
                    self.down.remove(&code);
                }
                if on
                    && code == KEY_ESC
                    && self.down.contains(&KEY_LEFTCTRL)
                    && self.down.contains(&KEY_LEFTALT)
                {
                    return (out, true);
                }
                if self.grabbed {
                    if (BTN_LEFT..=BTN_LAST).contains(&code) {
                        if on {
                            self.sent_buttons.insert(code)
                        } else {
                            self.sent_buttons.remove(&code)
                        };
                        out.push(Command::Button(code as u32, on));
                    } else {
                        if on {
                            self.sent_keys.insert(code)
                        } else {
                            self.sent_keys.remove(&code)
                        };
                        out.push(Command::Key(code as u32, on));
                    }
                }
            }
            EV_REL if self.grabbed => match code {
                REL_X => self.dx += value,
                REL_Y => self.dy += value,
                REL_WHEEL => out.push(Command::Axis(-value as f64, 0.0)),
                REL_HWHEEL => out.push(Command::Axis(0.0, value as f64)),
                _ => {}
            },
            EV_SYN if (self.dx, self.dy) != (0, 0) => {
                out.push(Command::Rel(self.dx as f64, self.dy as f64));
                (self.dx, self.dy) = (0, 0);
            }
            _ => {}
        }
        (out, false)
    }

    /// Lift everything the device still thinks is held.
    fn release_all(&mut self) -> Vec<Command> {
        let keys =
            std::mem::take(&mut self.sent_keys).into_iter().map(|c| Command::Key(c as u32, false));
        let buttons = std::mem::take(&mut self.sent_buttons)
            .into_iter()
            .map(|c| Command::Button(c as u32, false));
        keys.chain(buttons).collect()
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
    eprintln!("tdt: Ctrl+Alt+Esc gives mouse and keyboard back to this computer / takes them again; Ctrl+C quits");
    let mut f = Forwarder { grabbed: true, ..Default::default() };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(f: &mut Forwarder, evs: &[(u16, u16, i32)]) -> Vec<String> {
        evs.iter().flat_map(|&(t, c, v)| f.event(t, c, v).0).map(|c| c.to_string()).collect()
    }

    #[test]
    fn motion_is_batched_per_sync() {
        let mut f = Forwarder { grabbed: true, ..Default::default() };
        let out = feed(
            &mut f,
            &[(EV_REL, REL_X, 3), (EV_REL, REL_Y, -2), (EV_SYN, 0, 0), (EV_SYN, 0, 0)],
        );
        assert_eq!(out, vec!["r 3 -2"]);
    }

    #[test]
    fn buttons_keys_and_wheel() {
        let mut f = Forwarder { grabbed: true, ..Default::default() };
        let out = feed(
            &mut f,
            &[(EV_KEY, BTN_LEFT, 1), (EV_KEY, 30, 1), (EV_KEY, 30, 2), (EV_REL, REL_WHEEL, 1)],
        );
        assert_eq!(out, vec!["b 272 1", "k 30 1", "a -1 0"]);
        assert_eq!(f.release_all().len(), 2);
    }

    #[test]
    fn combo_toggles_and_nothing_flows_while_released() {
        let mut f = Forwarder { grabbed: true, ..Default::default() };
        feed(&mut f, &[(EV_KEY, KEY_LEFTCTRL, 1), (EV_KEY, KEY_LEFTALT, 1)]);
        assert!(f.event(EV_KEY, KEY_ESC, 1).1);
        f.grabbed = false;
        assert!(feed(&mut f, &[(EV_KEY, 30, 1), (EV_REL, REL_X, 5), (EV_SYN, 0, 0)]).is_empty());
    }
}
