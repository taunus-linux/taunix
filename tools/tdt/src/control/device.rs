//! The injection side on the device: a persistent virtual pointer and virtual keyboard.
use super::command::Command;
use crate::wl::{millis, Wl};
use keyboard_client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use pointer_client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, FromRawFd};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client as keyboard_client;
use wayland_protocols_wlr::virtual_pointer::v1::client as pointer_client;

/// Pixels per wheel step, as wl_pointer.axis counts.
const STEP: f64 = 15.0;
const XKB_V1: u32 = 1;

pub struct Device {
    wl: Wl,
    ptr: ZwlrVirtualPointerV1,
    kbd: ZwpVirtualKeyboardV1,
    buttons: BTreeSet<u32>,
    keys: BTreeSet<u32>,
}

fn keymap_text(layout: &str, variant: &str) -> String {
    let v = if variant.is_empty() { String::new() } else { format!("({variant})") };
    format!(
        "xkb_keymap {{\n xkb_keycodes {{ include \"evdev+aliases(qwerty)\" }};\n \
         xkb_types {{ include \"complete\" }};\n xkb_compat {{ include \"complete\" }};\n \
         xkb_symbols {{ include \"pc+{layout}{v}+inet(evdev)\" }};\n}};\n"
    )
}

/// The keymap travels as a file descriptor.
pub(crate) fn memfd(text: &str) -> Result<File, String> {
    let fd = unsafe { libc::memfd_create(c"tdt-keymap".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    let mut f = unsafe { File::from_raw_fd(fd) };
    f.write_all(text.as_bytes()).and(f.write_all(&[0])).map_err(|e| e.to_string())?;
    Ok(f)
}

impl Device {
    pub fn new() -> Result<Device, String> {
        let wl = Wl::connect()?;
        let ptr = wl.pointer_manager()?.create_virtual_pointer(Some(&wl.seat), &wl.qh, ());
        let kbd = wl.keyboard_manager()?.create_virtual_keyboard(&wl.seat, &wl.qh, ());
        let mut d = Device { wl, ptr, kbd, buttons: BTreeSet::new(), keys: BTreeSet::new() };
        d.set_layout("us", "")?;
        Ok(d)
    }

    fn set_layout(&mut self, layout: &str, variant: &str) -> Result<(), String> {
        let text = keymap_text(layout, variant);
        let f = memfd(&text)?;
        self.kbd.keymap(XKB_V1, f.as_fd(), text.len() as u32 + 1);
        self.wl.roundtrip()
    }

    /// Everything except `Frame`, which the server handles itself.
    pub fn apply(&mut self, c: &Command) -> Result<(), String> {
        let (w, h) = self.wl.size;
        match *c {
            Command::Move(x, y) => {
                self.ptr.motion_absolute(
                    millis(),
                    (x * w as f64) as u32,
                    (y * h as f64) as u32,
                    w,
                    h,
                );
                self.ptr.frame();
            }
            Command::Rel(dx, dy) => {
                self.ptr.motion(millis(), dx, dy);
                self.ptr.frame();
            }
            Command::Button(code, on) => {
                if on {
                    self.buttons.insert(code);
                } else {
                    self.buttons.remove(&code);
                }
                self.ptr.button(
                    millis(),
                    code,
                    if on { ButtonState::Pressed } else { ButtonState::Released },
                );
                self.ptr.frame();
            }
            Command::Axis(v, h) => {
                self.ptr.axis_source(AxisSource::Wheel);
                for (axis, steps) in [(Axis::VerticalScroll, v), (Axis::HorizontalScroll, h)] {
                    if steps != 0.0 {
                        self.ptr.axis(millis(), axis, steps * STEP);
                        self.ptr.axis_discrete(millis(), axis, steps * STEP, steps.round() as i32);
                    }
                }
                self.ptr.frame();
            }
            Command::Key(code, on) => {
                if on {
                    self.keys.insert(code);
                } else {
                    self.keys.remove(&code);
                }
                self.kbd.key(millis(), code, on as u32);
            }
            Command::Layout(ref l, ref v) => self.set_layout(l, v)?,
            Command::Frame => {}
        }
        self.wl.conn.flush().map_err(|e| e.to_string())
    }

    /// Lift everything still held, e.g. when the PC window closes mid-drag.
    pub fn release_all(&mut self) {
        for code in std::mem::take(&mut self.buttons) {
            self.ptr.button(millis(), code, ButtonState::Released);
            self.ptr.frame();
        }
        for code in std::mem::take(&mut self.keys) {
            self.kbd.key(millis(), code, 0);
        }
        let _ = self.wl.conn.flush();
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.release_all();
        self.ptr.destroy();
        self.kbd.destroy();
        let _ = self.wl.roundtrip();
    }
}
