//! Privacy indicator: one dot per privacy aspect (microphone, camera, location) while in use, a
//! ring while developer mode is on. A tap expands it with a label per entry; a tap anywhere else
//! (or 6 s) folds it. Apps connect through the sandbox socket and cannot create layer surfaces, so
//! nothing can cover it.
//!
//! Default: a small horizontal pill in the top right corner (where a top bar puts its status
//! icons). It stays on the home screen; over apps it shows for a few seconds when something starts
//! being used. Experimental (Settings > Developer): the system bar, a strip reserved along the left
//! or right edge with the pill always on it; the strip continues the app behind it (its edge
//! pixels, mirrored and blurred), or is glass for system apps.

mod backdrop;
mod indicator;
mod render;
mod sensing;

pub use sensing::start_sensors;

use std::time::{Duration, Instant};
use taunus_core::motion::Spring;
use taunus_core::settings::Settings;
use taunus_i18n::t;
use taunus_privacy::State as Sense;

const DOT: f32 = 14.0;
const GAP: f32 = 12.0;
const PAD: f32 = 16.0;
const W0: f32 = 28.0;
const EDGE: f32 = 4.0;
const TOPM: f32 = 10.0;
const SHADOW: f32 = 12.0;
pub const BAR: f32 = 36.0;
const OPEN_FOR: Duration = Duration::from_secs(6);
/// what a finger needs to hit
const TOUCH: f32 = 48.0;
/// around an entry's label: the dot before it, the margin after it
const ROW_PAD: f32 = 76.0;
/// over apps, the pill shows this long after a sensor (or developer mode) turned on
const FLASH_FOR: Duration = Duration::from_secs(5);

/// Height of the corner window: room for the expanded list (five rows) and its shadow.
pub fn corner_height(row_h: f32) -> u32 {
    (TOPM + 16.0 + row_h * 5.0 + SHADOW).ceil() as u32
}

const ASPECTS: [(&str, u32); 3] = [("mic", 0xff9f0a), ("camera", 0x30d158), ("location", 0x4da8ff)];
const DEV: (&str, u32) = ("dev", 0xd4d6dc);
const PHONE: (&str, u32) = ("phone", 0xbf5af2);

/// The name of a privacy entry (a key of ASPECTS or DEV).
fn label(key: &str) -> String {
    match key {
        "mic" => t!("shell.privacy-microphone"),
        "camera" => t!("shell.privacy-camera"),
        "location" => t!("shell.privacy-location"),
        "phone" => t!("phone.connected"),
        _ => t!("shell.developer-mode"),
    }
}

pub fn window_width(label_w: f32) -> u32 {
    (EDGE + ROW_PAD + label_w + SHADOW).ceil() as u32
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backdrop {
    None,
    System,
    Sampled,
}

pub struct Privacy {
    sensed: Sense,
    active: Sense,
    dev: bool,
    /// a companion app is connected
    phone: bool,
    sim: Option<Vec<String>>,
    pub open: bool,
    timer: Option<slint::Timer>,
    mode: Backdrop,
    edge: Option<slint::Image>,
    sampling: bool,
    left: bool,
    /// experimental system bar (vertical strip along the edge) instead of the corner pill
    pub bar: bool,
    /// Home button in the system bar (replaces the bottom navigation pill)
    pub home_btn: bool,
    /// the home screen is up: the corner pill stays
    home: bool,
    flash_until: Option<Instant>,
    p: Spring,
    label_w: f32,
    row_h: f32,
    /// the mute switch is on: microphones (and camera) are cut off in hardware
    pub muted: bool,
    /// the voice assistant records a question (its wake word listening does not count)
    pub voice_mic: bool,
}

impl Privacy {
    pub fn new(s: &Settings) -> Privacy {
        Privacy {
            sensed: Sense::default(),
            active: Sense::default(),
            dev: s.developer(),
            phone: false,
            sim: None,
            open: false,
            timer: None,
            mode: Backdrop::None,
            edge: None,
            sampling: false,
            left: s.bar_side() != "right",
            bar: s.system_bar(),
            home_btn: s.nav_home_button(),
            home: true,
            flash_until: None,
            p: Spring::new(0.0, 0.30, 0.9, 0.002),
            label_w: 120.0,
            row_h: 40.0,
            muted: false,
            voice_mic: false,
        }
    }

    fn on(&self, key: &str) -> bool {
        match key {
            "mic" => self.active.mic,
            "camera" => self.active.camera,
            "location" => self.active.location,
            _ => true,
        }
    }

    fn entries(&self) -> Vec<(&'static str, String, u32)> {
        let mut v: Vec<_> = ASPECTS.iter().map(|&(k, c)| (k, label(k), c)).collect();
        if self.phone {
            v.push((PHONE.0, label(PHONE.0), PHONE.1));
        }
        if self.dev {
            v.push((DEV.0, label(DEV.0), DEV.1));
        }
        v
    }

    /// The corner pill is up on the home screen, while expanded, and for a moment after a change.
    fn visible(&self) -> bool {
        self.bar || self.open || self.home || self.flash_until.is_some_and(|t| Instant::now() < t)
    }

    /// Collapsed pill: only what matters right now. Nothing -> no pill.
    fn shown(&self) -> Vec<(&'static str, String, u32)> {
        if !self.visible() {
            return Vec::new();
        }
        self.entries().into_iter().filter(|e| self.on(e.0)).collect()
    }

    fn ew(&self) -> f32 {
        ROW_PAD + self.label_w
    }

    fn win_w(&self) -> f32 {
        window_width(self.label_w) as f32
    }

    /// Home button rectangle in the privacy window when enabled.
    fn home_rect(&self) -> Option<(f32, f32, f32, f32)> {
        if !self.home_btn {
            return None;
        }
        if self.bar {
            let x = if self.left {
                (BAR - 32.0) / 2.0
            } else {
                self.win_w() - BAR + (BAR - 32.0) / 2.0
            };
            Some((x, TOPM, 32.0, 32.0))
        } else {
            Some((self.win_w() - EDGE - 40.0, TOPM, 40.0, 40.0))
        }
    }

    /// Where a touch counts as on `r`: a little around it, and at least a finger's size.
    fn touch_area((x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let (px, py) = (((TOUCH - w) / 2.0).max(6.0), ((TOUCH - h) / 2.0).max(6.0));
        (x - px, y - py, w + 2.0 * px, h + 2.0 * py)
    }

    /// The pill's rectangle in the window.
    fn rect(&self) -> (f32, f32, f32, f32) {
        let sh = self.shown();
        let n = sh.len() as f32;
        let long = 2.0 * PAD + DOT * n + GAP * (n - 1.0);
        // the bar stands along the edge, the corner pill lies along the top
        let (ch, cw) = match (sh.is_empty(), self.bar) {
            (true, _) => (0.0, 0.0),
            (false, true) => (long, W0),
            (false, false) => (W0, long),
        };
        let eh = 16.0 + self.row_h * self.entries().len() as f32;
        let p = self.p.value;
        let w = cw + (self.ew() - cw) * p;
        let h = ch + (eh - ch) * p;
        let (x, y) = if self.bar {
            let x = if self.left { EDGE } else { self.win_w() - EDGE - w };
            let y = if self.home_btn { TOPM + 40.0 } else { TOPM };
            (x, y)
        } else {
            let shift = if self.home_btn { 48.0 } else { 0.0 };
            let x = (self.win_w() - EDGE - shift - w).max(0.0);
            let y = if self.home_btn { TOPM + (40.0 - W0) / 2.0 * (1.0 - p) } else { TOPM };
            (x, y)
        };
        (x, y, w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::Privacy;

    #[test]
    fn small_things_get_a_finger_sized_touch_area() {
        let (x, y, w, h) = Privacy::touch_area((100.0, 10.0, 46.0, 28.0));
        assert!(w >= 48.0 && h >= 48.0, "{w} x {h}");
        assert_eq!((x + w / 2.0, y + h / 2.0), (123.0, 24.0), "centred on it");
        assert_eq!(Privacy::touch_area((0.0, 0.0, 200.0, 90.0)), (-6.0, -6.0, 212.0, 102.0));
    }
}
