//! Evdev touch input mapped through the device profile's touch name and display rotation.
use crate::fb::logical_xy;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0x00;
const BTN_TOUCH: u16 = 0x14a;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct InputAbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct InputEvent {
    tv_sec: i64,
    tv_usec: i64,
    kind: u16,
    code: u16,
    value: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TouchEvent {
    Down(f32, f32),
    Move(f32, f32),
    Up(f32, f32),
}

pub struct TouchInput {
    file: File,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    panel_w: usize,
    panel_h: usize,
    rotation: u16,
    scale: f32,
    slot: i32,
    down: bool,
    was_down: bool,
    raw_x: i32,
    raw_y: i32,
}

fn eviocgabs(axis: u16) -> libc::c_ulong {
    0x8018_4540 + axis as libc::c_ulong
}

fn find_device(want: &str) -> Option<PathBuf> {
    let mut entries: Vec<_> = std::fs::read_dir("/sys/class/input").ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("event") {
            continue;
        }
        let dev_name = std::fs::read_to_string(e.path().join("device/name")).unwrap_or_default();
        if dev_name.trim() == want {
            return Some(PathBuf::from("/dev/input").join(name));
        }
    }
    None
}

fn read_abs(fd: RawFd, mt: u16, single: u16, fallback_max: i32) -> (i32, i32) {
    for axis in [mt, single] {
        let mut info = InputAbsInfo::default();
        if unsafe { libc::ioctl(fd, eviocgabs(axis) as _, &mut info) } == 0
            && info.maximum > info.minimum
        {
            return (info.minimum, info.maximum);
        }
    }
    (0, fallback_max.max(1))
}

impl TouchInput {
    pub fn open(panel_w: usize, panel_h: usize, rotation: u16, scale: f32) -> Option<Self> {
        let want = taunus_device::get().ok()?.touch.as_ref()?.name.clone();
        let path = find_device(&want)?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&path)
            .map_err(|e| eprintln!("taunus-fb: cannot open {}: {e}", path.display()))
            .ok()?;
        let fd = file.as_raw_fd();
        let (min_x, max_x) = read_abs(fd, ABS_MT_POSITION_X, ABS_X, panel_w as i32 - 1);
        let (min_y, max_y) = read_abs(fd, ABS_MT_POSITION_Y, ABS_Y, panel_h as i32 - 1);
        Some(Self {
            file,
            min_x,
            max_x,
            min_y,
            max_y,
            panel_w,
            panel_h,
            rotation,
            scale,
            slot: 0,
            down: false,
            was_down: false,
            raw_x: min_x,
            raw_y: min_y,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    fn map_pos(&self) -> (f32, f32) {
        let span_x = (self.max_x - self.min_x).max(1) as f32;
        let span_y = (self.max_y - self.min_y).max(1) as f32;
        let fx = (((self.raw_x - self.min_x) as f32 / span_x).clamp(0.0, 1.0)
            * (self.panel_w.saturating_sub(1)) as f32)
            .round() as usize;
        let fy = (((self.raw_y - self.min_y) as f32 / span_y).clamp(0.0, 1.0)
            * (self.panel_h.saturating_sub(1)) as f32)
            .round() as usize;
        let (lx, ly) = logical_xy(self.rotation, self.panel_w, self.panel_h, fx, fy);
        (lx as f32 / self.scale, ly as f32 / self.scale)
    }

    pub fn poll_events(&mut self, out: &mut Vec<TouchEvent>) {
        let mut buf = [0u8; std::mem::size_of::<InputEvent>() * 32];
        loop {
            match self.file.read(&mut buf) {
                Ok(n) if n >= std::mem::size_of::<InputEvent>() => {
                    let count = n / std::mem::size_of::<InputEvent>();
                    for i in 0..count {
                        let ev: InputEvent = unsafe {
                            std::ptr::read_unaligned(
                                buf.as_ptr().add(i * std::mem::size_of::<InputEvent>())
                                    as *const InputEvent,
                            )
                        };
                        self.handle(ev, out);
                    }
                }
                _ => break,
            }
        }
    }

    fn handle(&mut self, ev: InputEvent, out: &mut Vec<TouchEvent>) {
        match (ev.kind, ev.code) {
            (EV_ABS, ABS_MT_SLOT) => self.slot = ev.value,
            (EV_ABS, ABS_MT_TRACKING_ID) if self.slot == 0 => self.down = ev.value >= 0,
            (EV_ABS, ABS_MT_POSITION_X) if self.slot == 0 => self.raw_x = ev.value,
            (EV_ABS, ABS_MT_POSITION_Y) if self.slot == 0 => self.raw_y = ev.value,
            (EV_ABS, ABS_X) => self.raw_x = ev.value,
            (EV_ABS, ABS_Y) => self.raw_y = ev.value,
            (EV_KEY, BTN_TOUCH) => self.down = ev.value != 0,
            (EV_SYN, SYN_REPORT) => {
                let (x, y) = self.map_pos();
                match (self.was_down, self.down) {
                    (false, true) => out.push(TouchEvent::Down(x, y)),
                    (true, true) => out.push(TouchEvent::Move(x, y)),
                    (true, false) => out.push(TouchEvent::Up(x, y)),
                    (false, false) => {}
                }
                self.was_down = self.down;
            }
            _ => {}
        }
    }
}
