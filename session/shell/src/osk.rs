//! On-screen keyboard on a full-screen top-layer surface that only takes input where the keyboard
//! is. Drag the handle to move it; drop it at the bottom and it docks (full width, numpad on the
//! right). Keys are typed through the virtual-keyboard protocol; an app's text field taking focus
//! (input-method) shows it, losing focus hides it.

use crate::{with, KeyCap, KeyPopup, Shell};
use slint::{ComponentHandle, VecModel};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use taunus_core::motion::Spring;
use taunus_core::settings::Settings;
use taunus_kbd::{self as kbd, Kind};

pub const FLOAT_W: f32 = 560.0;
pub const FLOAT_H: f32 = 373.0;
const HANDLE: f32 = 32.0;
const DOCK_H: f32 = 330.0;
const NUM_SHARE: f32 = 0.27;
const SNAP: f32 = 90.0;
const GAP: f32 = 8.0;
const LONG: Duration = Duration::from_millis(350);
const REPEAT: (Duration, Duration) = (Duration::from_millis(380), Duration::from_millis(55));
/// focus left a text field: wait this long before hiding (the next field may take it right away)
const HIDE_DELAY: Duration = Duration::from_millis(350);

type Rect = (f32, f32, f32, f32);

mod layout;
mod osk_keys;
mod render;
mod touch;
mod typing;
mod visibility;
pub use osk_keys::tv;

/// Which key: (numpad?, row, index).
type KeyId = (bool, usize, usize);

enum T {
    Hide,
    Drag,
    Key { key: kbd::Key, id: KeyId, rect: Rect, popup: Option<Vec<char>>, sel: usize, gen: u64 },
}

struct DragS {
    tid: i32,
    x0: f32,
    y0: f32,
    moved: bool,
    gx: f32,
    gy: f32,
    pos: (f32, f32),
}

pub struct Kbd {
    x: Spring,
    y: Spring,
    w: Spring,
    h: Spring,
    a: Spring,
    pub visible: bool,
    layer: &'static str,
    /// 0 off, 1 next letter, 2 caps lock
    shift: u8,
    shift_at: Instant,
    touches: HashMap<i32, T>,
    pos: HashMap<i32, (f32, f32)>,
    drag: Option<DragS>,
    snap_hint: bool,
    pub docked: bool,
    fx: Option<f32>,
    fy: Option<f32>,
    gen: u64,
    hide_timer: Option<slint::Timer>,
    keys: Rc<VecModel<KeyCap>>,
    popups: Rc<VecModel<KeyPopup>>,
    nav: osk_keys::KeyNav,
}

impl Kbd {
    pub fn new(s: &Settings) -> Kbd {
        let sp = || Spring::new(0.0, 0.3, 1.0, 0.4);
        let f = |k: &str| s.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        Kbd {
            x: sp(),
            y: sp(),
            w: sp(),
            h: sp(),
            a: Spring::new(0.0, 0.25, 1.0, 0.004),
            visible: false,
            layer: "abc",
            shift: 0,
            shift_at: Instant::now(),
            touches: HashMap::new(),
            pos: HashMap::new(),
            drag: None,
            snap_hint: false,
            docked: s.bool("kbd_docked") || tv(), // TV: docked only
            fx: f("kbd_x"),
            fy: f("kbd_y"),
            gen: 0,
            hide_timer: None,
            keys: Rc::new(VecModel::default()),
            popups: Rc::new(VecModel::default()),
            nav: Default::default(),
        }
    }

    fn rect(&self) -> Rect {
        (self.x.value, self.y.value, self.w.value, self.h.value)
    }

    fn springs(&mut self) -> [&mut Spring; 5] {
        [&mut self.x, &mut self.y, &mut self.w, &mut self.h, &mut self.a]
    }

    /// What a key shows and types: capitals while shifted, symbols on the number keys.
    fn face(&self, ch: char) -> char {
        if self.shift == 0 {
            return ch;
        }
        kbd::SHIFT_DIGITS
            .iter()
            .find(|(d, _)| *d == ch)
            .map(|(_, s)| *s)
            .unwrap_or_else(|| kbd::upper(ch))
    }
}

fn first(s: &str) -> char {
    s.chars().next().unwrap_or(' ')
}

impl Shell {
    pub fn setup_kbd(&mut self) {
        self.w.kbd.set_keys(self.kbd.keys.clone().into());
        self.w.kbd.set_popups(self.kbd.popups.clone().into());
        if let Some(l) = crate::layer_of(self.w.kbd.window()) {
            l.set_touch_handler(|t| {
                with(|sh| sh.kbd_touch(t));
            });
        }
    }
}
