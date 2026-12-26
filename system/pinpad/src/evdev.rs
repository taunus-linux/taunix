//! The input devices taunus-authd opened and grabbed for this program (EVIOCGRAB: nobody else gets their events,
//! and the kernel drops what another client writes into them). Touch becomes pointer positions, keys become [`Key`]s.
use crate::touch::{Axis, TouchMap};
use std::os::fd::RawFd;

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const BTN_TOUCH: u16 = 0x14a;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Digit(u8),
    Back,
    Enter,
    Cancel,
}

/// What the keyboard or remote's key code means here.
pub fn key_of(code: u16) -> Option<Key> {
    Some(match code {
        2..=10 => Key::Digit((code - 1) as u8),
        11 => Key::Digit(0),
        // keypad: 7 8 9 / 4 5 6 / 1 2 3 / 0
        71..=73 => Key::Digit(code as u8 - 64),
        75..=77 => Key::Digit(code as u8 - 71),
        79..=81 => Key::Digit(code as u8 - 78),
        82 => Key::Digit(0),
        14 | 111 => Key::Back,
        28 | 96 | 352 => Key::Enter,
        // ESC, BACK
        1 | 158 => Key::Cancel,
        _ => return None,
    })
}

/// A key the phone presses (authd's feed): a digit, `back` or `ok`.
pub fn key_of_word(word: &str) -> Option<Key> {
    match word {
        "back" => Some(Key::Back),
        "ok" => Some(Key::Enter),
        d if d.len() == 1 => d.parse().ok().map(Key::Digit),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Down(f32, f32),
    Move(f32, f32),
    Up,
    Key(Key),
}

/// The value range of an absolute axis (EVIOCGABS).
pub fn abs_range(fd: RawFd, axis: u16) -> Option<Axis> {
    let mut info = [0i32; 6]; // value, minimum, maximum, fuzz, flat, resolution
                              // _IOR('E', 0x40 + axis, struct input_absinfo)
    let req = (2u64 << 30)
        | ((std::mem::size_of_val(&info) as u64) << 16)
        | (0x45 << 8)
        | (0x40 + axis as u64);
    (unsafe { libc::ioctl(fd, req as _, info.as_mut_ptr()) } == 0)
        .then_some(Axis { min: info[1], max: info[2] })
}

pub fn touch_axes(fd: RawFd) -> Option<(Axis, Axis)> {
    Some((abs_range(fd, ABS_X)?, abs_range(fd, ABS_Y)?))
}

/// One touch device's events, turned into [`Input`]s: single-touch emulation (BTN_TOUCH, ABS_X, ABS_Y). Positions
/// are fractions of the window (0 to 1); the window knows its size.
pub struct Touch {
    map: TouchMap,
    raw: (i32, i32),
    down: bool,
    was_down: bool,
}

impl Touch {
    pub fn new(map: TouchMap) -> Touch {
        Touch { map, raw: (0, 0), down: false, was_down: false }
    }

    /// One event; the input to send once a report is complete.
    pub fn event(&mut self, kind: u16, code: u16, value: i32) -> Option<Input> {
        match (kind, code) {
            (EV_ABS, ABS_X) => self.raw.0 = value,
            (EV_ABS, ABS_Y) => self.raw.1 = value,
            (EV_KEY, BTN_TOUCH) => self.down = value != 0,
            (EV_SYN, 0) => {
                let (x, y) = self.map.logical(self.raw, (1.0, 1.0));
                let out = match (self.was_down, self.down) {
                    (false, true) => Some(Input::Down(x, y)),
                    (true, true) => Some(Input::Move(x, y)),
                    (true, false) => Some(Input::Up),
                    (false, false) => None,
                };
                self.was_down = self.down;
                return out;
            }
            _ => {}
        }
        None
    }
}

/// Read `fds` until one fails (the program is going away). `touch` is the touchscreen, the others give keys.
pub fn run(touch: Option<(RawFd, Touch)>, keys: Vec<RawFd>, send: impl Fn(Input)) {
    let mut touch = touch;
    let mut fds: Vec<libc::pollfd> = touch
        .iter()
        .map(|(fd, _)| *fd)
        .chain(keys.iter().copied())
        .map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 })
        .collect();
    let mut buf = [unsafe { std::mem::zeroed::<libc::input_event>() }; 32];
    loop {
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) } < 0
            && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
        {
            return;
        }
        for p in fds.iter().filter(|p| p.revents != 0) {
            let n =
                unsafe { libc::read(p.fd, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf)) };
            if n <= 0 {
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock
                {
                    continue;
                }
                return;
            }
            for e in &buf[..n as usize / std::mem::size_of::<libc::input_event>()] {
                match touch.as_mut().filter(|(fd, _)| *fd == p.fd) {
                    Some((_, t)) => {
                        if let Some(i) = t.event(e.type_, e.code, e.value) {
                            send(i);
                        }
                    }
                    None => {
                        // a key press (1) or its repeat (2)
                        if e.type_ == EV_KEY && e.value != 0 {
                            if let Some(k) = key_of(e.code) {
                                send(Input::Key(k));
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_phone_keys() {
        use super::{key_of_word, Key};
        assert_eq!(key_of_word("7"), Some(Key::Digit(7)));
        assert_eq!(key_of_word("ok"), Some(Key::Enter));
        assert_eq!(key_of_word("back"), Some(Key::Back));
        assert_eq!((key_of_word("10"), key_of_word("x"), key_of_word("")), (None, None, None));
    }

    use super::*;

    #[test]
    fn keys() {
        assert_eq!(key_of(2), Some(Key::Digit(1)));
        assert_eq!(key_of(10), Some(Key::Digit(9)));
        assert_eq!(key_of(11), Some(Key::Digit(0)));
        // keypad 7 8 9 4 5 6 1 2 3 0
        let pad: Vec<_> =
            [71, 72, 73, 75, 76, 77, 79, 80, 81, 82].iter().map(|c| key_of(*c)).collect();
        let want: Vec<_> =
            [7, 8, 9, 4, 5, 6, 1, 2, 3, 0].iter().map(|d| Some(Key::Digit(*d))).collect();
        assert_eq!(pad, want);
        assert_eq!(
            (key_of(28), key_of(14), key_of(1), key_of(30)),
            (Some(Key::Enter), Some(Key::Back), Some(Key::Cancel), None)
        );
    }

    #[test]
    fn a_touch_is_down_moves_and_up() {
        let map = TouchMap {
            x: Axis { min: 0, max: 100 },
            y: Axis { min: 0, max: 100 },
            calibration: None,
            rotation: 0,
        };
        let mut t = Touch::new(map);
        assert_eq!(t.event(EV_ABS, ABS_X, 50), None);
        assert_eq!(t.event(EV_ABS, ABS_Y, 25), None);
        assert_eq!(t.event(EV_KEY, BTN_TOUCH, 1), None);
        assert_eq!(t.event(EV_SYN, 0, 0), Some(Input::Down(0.5, 0.25)));
        t.event(EV_ABS, ABS_X, 60);
        assert_eq!(t.event(EV_SYN, 0, 0), Some(Input::Move(0.6, 0.25)));
        t.event(EV_KEY, BTN_TOUCH, 0);
        assert_eq!(t.event(EV_SYN, 0, 0), Some(Input::Up));
        assert_eq!(t.event(EV_SYN, 0, 0), None);
    }
}
