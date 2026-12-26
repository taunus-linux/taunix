//! Privacy indicator: one dot per privacy aspect (microphone, camera, location) while in use, a ring
//! while developer mode is on. A tap expands it with a label per entry; a tap anywhere else (or 6 s)
//! folds it. Apps connect through the sandbox socket and cannot create layer surfaces, so nothing can
//! cover it.
//!
//! Default: a small horizontal pill in the top right corner (where a top bar puts its status icons).
//! It stays on the home screen; over apps it shows for a few seconds when something starts being
//! used. Experimental (Settings > Developer): the system bar, a strip reserved along the left or
//! right edge with the pill always on it; the strip continues the app behind it (its edge pixels,
//! mirrored and blurred), or is glass for system apps.
use crate::{clamp01, with, Mark, Shell};
use slint::{Color, ComponentHandle, VecModel};
use std::rc::Rc;
use std::time::{Duration, Instant};
use taunus_core::motion::Spring;
use taunus_core::settings::Settings;
use taunus_i18n::t;
use taunus_nav::State;
use taunus_privacy::{Sensors, State as Sense};
use taunus_wl::{Anchor, Touch};

const DOT: f32 = 14.0;
const GAP: f32 = 12.0;
const PAD: f32 = 16.0;
const W0: f32 = 28.0;
const EDGE: f32 = 4.0;
const TOPM: f32 = 10.0;
const SHADOW: f32 = 12.0;
pub const BAR: f32 = 36.0;
const OPEN_FOR: Duration = Duration::from_secs(6);
const ROW_H: f32 = 38.0;
/// over apps, the pill shows this long after a sensor (or developer mode) turned on
const FLASH_FOR: Duration = Duration::from_secs(5);

/// Height of the corner window: room for the expanded list (four rows) and its shadow.
pub fn corner_height() -> u32 {
    (TOPM + 16.0 + ROW_H * 5.0 + SHADOW).ceil() as u32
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
    (EDGE + 70.0 + label_w + SHADOW).ceil() as u32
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
        70.0 + self.label_w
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
        let eh = 16.0 + ROW_H * self.entries().len() as f32;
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

fn rgb(c: u32) -> Color {
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color::from_rgb_u8(f(a.red(), b.red()), f(a.green(), b.green()), f(a.blue(), b.blue()))
}

impl Shell {
    pub fn setup_privacy(&mut self) {
        let lw = self.w.privacy.get_label_w();
        if lw > 10.0 {
            self.privacy.label_w = lw;
        }
        self.privacy_place();
        if let Some(l) = crate::layer_of(self.w.privacy.window()) {
            l.set_touch_handler(|t| {
                if let Touch::Down { x, y, .. } = t {
                    with(|sh| sh.privacy_press(x, y));
                }
            });
        }
        if let Some(l) = crate::layer_of(self.w.catcher.window()) {
            l.set_touch_handler(|t| {
                if matches!(t, Touch::Down { .. }) {
                    crate::later(|sh| sh.privacy_fold());
                }
            });
        }
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(2), || {
            with(|sh| sh.refresh_backdrop());
        });
        self._timers_push(t);
        self.privacy_render();
    }

    /// Size, edge and reserved strip of the layer surface for the current mode.
    fn privacy_place(&self) {
        let pr = &self.privacy;
        let width = window_width(pr.label_w);
        let (bar, left) = (pr.bar, pr.left);
        // TV: the corner indicator stays inside the overscan-safe area
        let t = self.w.privacy.global::<crate::Theme>();
        let safe = (t.get_safe_y() as i32, t.get_safe_x() as i32);
        if let Some(l) = crate::layer_of(self.w.privacy.window()) {
            l.update(|s| {
                s.margin = if bar { (0, 0, 0, 0) } else { (safe.0, safe.1, 0, 0) };
                if bar {
                    s.size = (width, 0);
                    s.anchor = Anchor::TOP
                        | Anchor::BOTTOM
                        | if left { Anchor::LEFT } else { Anchor::RIGHT };
                    s.exclusive = BAR as i32;
                } else {
                    s.size = (width, corner_height());
                    s.anchor = Anchor::TOP | Anchor::RIGHT;
                    s.exclusive = 0;
                }
            });
        }
    }

    /// `bar on|off`: the experimental system bar.
    pub fn privacy_set_bar(&mut self, on: bool) {
        if on == self.privacy.bar {
            return;
        }
        self.privacy.bar = on;
        self.privacy.mode = Backdrop::None;
        self.privacy.edge = None;
        self.privacy_place();
        self.privacy_render();
        self.raise_privacy_soon();
        slint::Timer::single_shot(Duration::from_millis(500), || {
            with(|sh| sh.refresh_backdrop());
        });
    }

    fn _timers_push(&mut self, t: slint::Timer) {
        // kept alive for the life of the shell
        std::mem::forget(t);
    }

    fn privacy_press(&mut self, x: f32, y: f32) {
        if let Some((hx, hy, hw, hh)) = self.privacy.home_rect() {
            if hx - 6.0 <= x && x <= hx + hw + 6.0 && hy - 6.0 <= y && y <= hy + hh + 6.0 {
                if self.privacy.open {
                    self.privacy_fold();
                }
                if !self.in_setup() {
                    self.go_home(false);
                }
                return;
            }
        }
        let (rx, ry, rw, rh) = self.privacy.rect();
        if rw < 1.0 || !(rx - 6.0 <= x && x <= rx + rw + 6.0 && ry - 6.0 <= y && y <= ry + rh + 6.0)
        {
            return;
        }
        let open = !self.privacy.open;
        self.privacy_expand(open);
    }

    pub fn set_nav_home_button(&mut self, on: bool) {
        if on == self.privacy.home_btn {
            return;
        }
        self.privacy.home_btn = on;
        self.update_chrome();
        self.privacy_render();
    }

    pub fn privacy_expand(&mut self, on: bool) {
        self.privacy.open = on;
        self.privacy.p.to(if on { 1.0 } else { 0.0 }, None, None);
        self.privacy.timer = None;
        if on {
            let _ = self.w.catcher.show();
            self.raise_privacy_soon(); // the pill goes back above the catcher
            let t = slint::Timer::default();
            t.start(slint::TimerMode::SingleShot, OPEN_FOR, || {
                with(|sh| sh.privacy_fold());
            });
            self.privacy.timer = Some(t);
        } else {
            let _ = self.w.catcher.hide();
        }
        self.animate();
    }

    pub fn privacy_fold(&mut self) {
        self.privacy.timer = None;
        if self.privacy.open {
            self.privacy_expand(false);
        }
    }

    pub fn privacy_set_side(&mut self, side: &str) {
        let left = side != "right";
        if left == self.privacy.left {
            return;
        }
        self.privacy.left = left;
        self.privacy.edge = None;
        self.privacy_place();
        self.privacy_render();
        self.raise_privacy_soon();
        slint::Timer::single_shot(Duration::from_millis(500), || {
            with(|sh| sh.refresh_backdrop());
        });
    }

    pub fn privacy_set_sim(&mut self, spec: &str) {
        self.privacy.sim = if spec.is_empty() || spec == "off" {
            None
        } else {
            Some(spec.split(',').map(String::from).collect())
        };
        self.privacy_apply();
    }

    fn privacy_sensed(&mut self, s: Sense) {
        self.privacy.sensed = s;
        self.privacy_apply();
    }

    pub fn privacy_set_phone(&mut self, on: bool) {
        self.privacy.phone = on;
        if on {
            self.privacy.flash_until = Some(Instant::now() + FLASH_FOR);
            slint::Timer::single_shot(FLASH_FOR + Duration::from_millis(50), || {
                with(|sh| sh.privacy_render());
            });
        }
        self.privacy_render();
    }

    pub fn privacy_read_dev(&mut self) {
        self.privacy.dev = Settings::load().developer();
        self.privacy_render();
    }

    pub fn privacy_apply(&mut self) {
        let pr = &mut self.privacy;
        let now = match &pr.sim {
            Some(v) => Sense {
                mic: v.iter().any(|k| k == "mic"),
                camera: v.iter().any(|k| k == "camera"),
                location: v.iter().any(|k| k == "location"),
            },
            None => {
                let mut s = pr.sensed;
                s.mic = (s.mic || pr.voice_mic) && !pr.muted;
                s.camera &= !pr.muted;
                s
            }
        };
        let dev = Settings::load().developer();
        if now != pr.active || dev != pr.dev {
            let started = (now.mic && !pr.active.mic)
                || (now.camera && !pr.active.camera)
                || (now.location && !pr.active.location)
                || (dev && !pr.dev);
            pr.active = now;
            pr.dev = dev;
            if started {
                pr.flash_until = Some(Instant::now() + FLASH_FOR);
                slint::Timer::single_shot(FLASH_FOR + Duration::from_millis(50), || {
                    with(|sh| sh.privacy_render());
                });
            }
            self.privacy_render();
        }
    }

    pub fn privacy_step(&mut self, dt: f32) -> bool {
        if self.privacy.p.settled() {
            return false;
        }
        self.privacy.p.step(dt);
        self.privacy_render();
        true
    }

    pub fn privacy_apply_input(&self) {
        let s = 6.0;
        let mut rects = Vec::new();
        let (x, y, w, h) = self.privacy.rect();
        if w >= 1.0 && h >= 1.0 {
            rects.push((
                (x - s) as i32,
                (y - s) as i32,
                (w + 2.0 * s) as i32,
                (h + 2.0 * s) as i32,
            ));
        }
        if let Some((hx, hy, hw, hh)) = self.privacy.home_rect() {
            rects.push((
                (hx - s) as i32,
                (hy - s) as i32,
                (hw + 2.0 * s) as i32,
                (hh + 2.0 * s) as i32,
            ));
        }
        crate::input(self.w.privacy.window(), Some(&rects));
    }

    pub fn privacy_render(&mut self) {
        let pr = &self.privacy;
        let ui = &self.w.privacy;
        let (x, y, w, h) = pr.rect();
        let p = pr.p.value;
        ui.set_rx(x);
        ui.set_ry(y);
        ui.set_rw(w);
        ui.set_rh(h);
        if let Some((hx, hy, hw, hh)) = pr.home_rect() {
            ui.set_home_btn(true);
            ui.set_hx(hx);
            ui.set_hy(hy);
            ui.set_hw(hw);
            ui.set_hh(hh);
        } else {
            ui.set_home_btn(false);
            ui.set_hw(0.0);
            ui.set_hh(0.0);
        }
        ui.set_bar(BAR);
        ui.set_strip_x(if pr.left { 0.0 } else { pr.win_w() - BAR });
        ui.set_strip(match (pr.mode, &pr.edge) {
            (Backdrop::System, _) => 1,
            (Backdrop::Sampled, Some(_)) => 2,
            _ => 0,
        });
        if let Some(e) = &pr.edge {
            ui.set_edge(e.clone());
        }
        let a_dots = clamp01(1.0 - 2.2 * p);
        let a_rows = clamp01(2.2 * p - 1.2);
        ui.set_a_dots(a_dots);
        ui.set_a_rows(a_rows);
        let surface = self.surface_color;
        let col = |c: u32, on: bool| mix(rgb(c), surface, if on { 0.0 } else { 0.80 });
        let text = Color::from_rgb_u8(0xf3, 0xf2, 0xf5);
        let dots: Vec<Mark> = pr
            .shown()
            .iter()
            .enumerate()
            .map(|(i, (k, _, c))| Mark {
                x: if !pr.bar {
                    PAD + i as f32 * (DOT + GAP) + DOT / 2.0
                } else if pr.left {
                    W0 / 2.0
                } else {
                    w - W0 / 2.0
                },
                y: if pr.bar { PAD + i as f32 * (DOT + GAP) + DOT / 2.0 } else { W0 / 2.0 },
                color: col(*c, true),
                on: true,
                dev: *k == "dev",
                label: "".into(),
                label_color: text,
            })
            .collect();
        let rows: Vec<Mark> = pr
            .entries()
            .iter()
            .enumerate()
            .map(|(i, (k, n, c))| {
                let on = pr.on(k);
                Mark {
                    x: 30.0,
                    y: 8.0 + i as f32 * ROW_H + ROW_H / 2.0,
                    color: col(*c, on),
                    on,
                    dev: *k == "dev",
                    label: n.as_str().into(),
                    label_color: if on { text } else { text.with_alpha(0.62) },
                }
            })
            .collect();
        ui.set_dots(Rc::new(VecModel::from(dots)).into());
        ui.set_rows(Rc::new(VecModel::from(rows)).into());
        self.privacy_apply_input();
    }

    // ---- the strip along the edge: nothing on the home screen, glass behind system apps,
    //      sampled from the app's own edge otherwise
    pub fn refresh_backdrop(&mut self) {
        let home = self.nav.state == State::Home;
        if home != self.privacy.home {
            self.privacy.home = home;
            self.privacy_render();
        }
        let mut mode = Backdrop::None;
        if self.privacy.bar && self.nav.state == State::App {
            let app_id = self
                .front()
                .and_then(|h| self.tops.get(&h))
                .map(|t| t.app_id.clone())
                .unwrap_or_default();
            mode = if app_id == taunus_core::SETTINGS_APP_ID || app_id == taunus_core::SETUP_APP_ID
            {
                Backdrop::System
            } else {
                Backdrop::Sampled
            };
        }
        if mode != self.privacy.mode {
            self.privacy.mode = mode;
            self.privacy.edge = None;
            self.privacy_render();
            if mode == Backdrop::Sampled {
                slint::Timer::single_shot(Duration::from_millis(600), || {
                    with(|sh| sh.refresh_backdrop()); // once the app has drawn
                });
            }
        }
        let pr = &self.privacy;
        if mode == Backdrop::Sampled && !pr.sampling && !pr.open && pr.p.value < 0.01 {
            self.privacy_sample();
        }
    }

    /// Grab the app's outermost BAR pixels next to the strip, mirror them across the seam and blur
    /// them (scaled down with area averaging, drawn back up smoothly): no line, no clashing colour.
    fn privacy_sample(&mut self) {
        let (sw, sh) = self.size;
        let x = if self.privacy.left { BAR } else { (sw - 2.0 * BAR).max(0.0) };
        let geo = format!("{},0 {}x{}", x as i32, BAR as i32, sh as i32);
        self.privacy.sampling = true;
        std::thread::spawn(move || {
            let img = crate::grim(&["-g", &geo, "-s", "1", "-t", "ppm", "-"]).and_then(|d| {
                let (w, h, px) = crate::parse_ppm(&d)?;
                Some(blur_strip(w, h, px))
            });
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| {
                    sh.privacy.sampling = false;
                    if let Some(px) = img {
                        if sh.privacy.mode == Backdrop::Sampled {
                            sh.privacy.edge = Some(slint::Image::from_rgb8(px));
                            sh.privacy_render();
                        }
                    }
                });
            });
        });
    }
}

/// Mirror horizontally, then average down to 5 x max(8, h/10).
fn blur_strip(w: usize, h: usize, px: &[u8]) -> slint::SharedPixelBuffer<slint::Rgb8Pixel> {
    let (ow, oh) = (5usize, (h / 10).max(8));
    let mut out = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(ow as u32, oh as u32);
    let dst = out.make_mut_slice();
    for oy in 0..oh {
        let (y0, y1) = (oy * h / oh, ((oy + 1) * h / oh).max(oy * h / oh + 1));
        for ox in 0..ow {
            // mirrored: output column 0 (at the seam) comes from the source column next to the seam
            let (sx0, sx1) = (ox * w / ow, ((ox + 1) * w / ow).max(ox * w / ow + 1));
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            for y in y0..y1.min(h) {
                for sx in sx0..sx1.min(w) {
                    let x = w - 1 - sx;
                    let i = (y * w + x) * 3;
                    acc[0] += px[i] as u32;
                    acc[1] += px[i + 1] as u32;
                    acc[2] += px[i + 2] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            dst[oy * ow + ox] = slint::Rgb8Pixel {
                r: (acc[0] / n) as u8,
                g: (acc[1] / n) as u8,
                b: (acc[2] / n) as u8,
            };
        }
    }
    out
}

/// Sensors are polled on a thread once a second (GeoClue goes over D-Bus).
pub fn start_sensors() {
    let _ = std::thread::Builder::new().name("taunus-sensors".into()).spawn(|| {
        let mut sensors = Sensors::default();
        let mut last = None;
        loop {
            let s = sensors.read();
            if last != Some(s) {
                last = Some(s);
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.privacy_sensed(s));
                });
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}
