//! On-screen keyboard on a full-screen top-layer surface that only takes input where the keyboard
//! is. Drag the handle to move it; drop it at the bottom and it docks (full width, numpad on the
//! right). Keys are typed through the virtual-keyboard protocol; an app's text field taking focus
//! (input-method) shows it, losing focus hides it.
use crate::{clamp01, with, KeyCap, KeyPopup, Shell, PILL_HEIGHT};
use slint::{ComponentHandle, Model, VecModel};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use taunus_core::motion::{lerp, Spring};
use taunus_core::settings::Settings;
use taunus_kbd::{self as kbd, Kind};
use taunus_wl::Touch;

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

#[path = "osk_keys.rs"]
mod osk_keys;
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

    // ---- geometry
    fn float_rect(&self) -> Rect {
        let (sw, sh) = self.size;
        let x = self.kbd.fx.unwrap_or((sw - FLOAT_W) / 2.0);
        let y = self.kbd.fy.unwrap_or(sh - FLOAT_H - PILL_HEIGHT - 20.0);
        (
            x.clamp(0.0, (sw - FLOAT_W).max(0.0)),
            y.clamp(0.0, (sh - FLOAT_H).max(0.0)),
            FLOAT_W,
            FLOAT_H,
        )
    }

    fn dock_rect(&self) -> Rect {
        let (sw, sh) = self.size;
        (0.0, sh - DOCK_H, sw, DOCK_H)
    }

    fn target_rect(&self) -> Rect {
        if self.kbd.docked {
            self.dock_rect()
        } else {
            self.float_rect()
        }
    }

    fn kbd_go(&mut self, r: Rect, snap: bool) {
        // apps move their text fields out of the keyboard's way: tell them where it is going to be
        let on_screen = r.1 < self.size.1 - 1.0;
        taunus_core::keyboard::publish(on_screen.then_some(taunus_core::keyboard::Rect {
            x: r.0,
            y: r.1,
            w: r.2,
            h: r.3,
        }));
        let k = &mut self.kbd;
        for (s, v) in [&mut k.x, &mut k.y, &mut k.w, &mut k.h].into_iter().zip([r.0, r.1, r.2, r.3])
        {
            if snap {
                s.snap(v, 0.0);
            } else {
                s.to(v, None, None);
            }
        }
        self.animate();
    }

    /// 0 floating .. 1 docked
    fn dockness(&self, w: f32) -> f32 {
        clamp01((w - FLOAT_W) / (self.size.0 - FLOAT_W).max(1.0))
    }

    /// Every key of the current layer laid out in the panel rect.
    fn layout(&self, (x, y, w, h): Rect) -> Vec<(kbd::Key, KeyId, Rect)> {
        let d = self.dockness(w);
        let pad = 10.0;
        // docked: room for the nav pill (TV: no pill, the safe area)
        let bottom = if tv() { 40.0 } else { lerp(10.0, PILL_HEIGHT + 6.0, d) };
        let top = y + HANDLE;
        let key_h = (y + h - bottom - top - 3.0 * GAP) / 4.0;
        let num_w = d * w * NUM_SHARE;
        let unit = (w - num_w - 2.0 * pad) / 10.0;
        let mut out = Vec::new();
        for (r, row) in kbd::layer(self.kbd.layer).rows.iter().enumerate() {
            let mut kx = x + pad + row.indent * unit;
            let ky = top + r as f32 * (key_h + GAP);
            for (i, key) in row.keys.iter().enumerate() {
                let kw = key.width * unit;
                out.push((*key, (false, r, i), (kx + GAP / 2.0, ky, kw - GAP, key_h)));
                kx += kw;
            }
        }
        if num_w > 40.0 {
            let nunit = (num_w - pad - 14.0) / 4.0;
            for (r, row) in kbd::NUMPAD.iter().enumerate() {
                let mut kx = x + w - num_w + 14.0;
                let ky = top + r as f32 * (key_h + GAP);
                for (i, key) in row.iter().enumerate() {
                    let kw = key.width * nunit;
                    out.push((*key, (true, r, i), (kx + GAP / 2.0, ky, kw - GAP, key_h)));
                    kx += kw;
                }
            }
        }
        out
    }

    fn key_at(&self, x: f32, y: f32) -> Option<(kbd::Key, KeyId, Rect)> {
        let g = GAP / 2.0;
        self.layout(self.kbd.rect()).into_iter().find(|(_, _, (kx, ky, kw, kh))| {
            kx - g <= x && x <= kx + kw + g && ky - g <= y && y <= ky + kh + g
        })
    }

    // ---- show / hide
    pub fn kbd_show(&mut self) {
        self.kbd.hide_timer = None;
        if self.kbd.visible && self.kbd.a.target > 0.0 {
            return;
        }
        if self.proto.as_ref().is_some_and(|p| !p.can_type()) {
            eprintln!("taunus-shell: keyboard shown, but typing is unavailable");
        }
        let (tx, ty, tw, th) = self.target_rect();
        if !self.kbd.visible {
            self.kbd_go((tx, self.size.1, tw, th), true);
            self.kbd.a.snap(0.0, 0.0);
            self.kbd.visible = true;
            let _ = self.w.kbd.show();
        }
        self.kbd_go((tx, ty, tw, th), false);
        self.kbd.a.to(1.0, None, None);
        if tv() {
            self.osk_keys_begin();
        }
        self.kbd_render();
        self.animate();
    }

    pub fn kbd_hide(&mut self) {
        self.kbd.hide_timer = None;
        if !self.kbd.visible || self.kbd.a.target == 0.0 {
            return;
        }
        let k = &mut self.kbd;
        k.drag = None;
        k.touches.clear();
        k.layer = "abc";
        k.shift = 0;
        self.osk_keys_end();
        let (x, _, w, h) = self.kbd.rect();
        self.kbd_go((x, self.size.1, w, h), false);
        self.kbd.a.to(0.0, None, None);
        self.animate();
    }

    pub fn kbd_toggle(&mut self) {
        if self.kbd.visible && self.kbd.a.target > 0.0 {
            self.kbd_hide();
        } else {
            self.kbd_show();
        }
    }

    /// An app's text field got or lost focus.
    pub fn kbd_follow_text_input(&mut self, on: bool) {
        if on {
            // a hardware keyboard (or a remote session typing) makes the on-screen one pointless; the pill still toggles it
            // (TV: remotes often say they have letters; a keyboard's first key hides it there)
            let hw = !tv() && taunus_core::hw::physical_keyboard_present();
            if hw || taunus_core::hw::remote_control_active() {
                return;
            }
            if !self.lock.locked
                && matches!(self.nav.state, taunus_nav::State::App | taunus_nav::State::Home)
            {
                self.kbd_show();
            }
        } else {
            let t = slint::Timer::default();
            t.start(slint::TimerMode::SingleShot, HIDE_DELAY, || {
                with(|sh| sh.kbd_hide());
            });
            self.kbd.hide_timer = Some(t);
        }
    }

    pub fn kbd_step(&mut self, dt: f32) -> bool {
        if !self.kbd.visible {
            return false;
        }
        let mut busy = false;
        for s in self.kbd.springs() {
            if !s.settled() {
                s.step(dt);
                busy = true;
            }
        }
        if !busy && self.kbd.a.target == 0.0 {
            self.kbd.visible = false;
            let _ = self.w.kbd.hide();
            return false;
        }
        self.kbd_render();
        busy
    }

    fn kbd_update_input(&self) {
        if !self.kbd.visible {
            return;
        }
        if self.kbd.drag.as_ref().is_some_and(|d| d.moved) {
            crate::input(self.w.kbd.window(), None); // never lose the finger while dragging
        } else {
            let (x, y, w, h) = self.kbd.rect();
            crate::input(
                self.w.kbd.window(),
                Some(&[(x as i32, y as i32 - 4, w as i32 + 1, h as i32 + 8)]),
            );
        }
    }

    fn kbd_render(&mut self) {
        self.kbd_update_input();
        let k = &self.kbd;
        let a = clamp01(k.a.value);
        let (x, y, w, h) = k.rect();
        let d = self.dockness(w);
        let ui = &self.w.kbd;
        ui.set_px(x);
        ui.set_py(y);
        ui.set_pw(w);
        ui.set_ph(h);
        ui.set_rt(lerp(28.0, 22.0, d));
        ui.set_rb(lerp(28.0, 0.0, d)); // docked: square bottom corners, flush with the screen
        ui.set_alpha(a);
        ui.set_snap_hint(k.snap_hint);
        ui.set_dock_y(self.size.1 - DOCK_H);
        let ic = ui.global::<crate::Icon>();
        let pressed: HashMap<KeyId, bool> = k
            .touches
            .values()
            .filter_map(|t| if let T::Key { id, .. } = t { Some((*id, true)) } else { None })
            .collect();
        let mut caps = Vec::new();
        for (key, id, (kx, ky, kw, kh)) in self.layout((x, y, w, h)) {
            let (focus, down) = self.osk_focus(id);
            let is_pressed = pressed.contains_key(&id) || down;
            let special = matches!(key.kind, Kind::Shift | Kind::Back | Kind::Mode);
            let lock = key.kind == Kind::Shift && k.shift == 2;
            let style = if is_pressed || lock {
                2
            } else if key.kind == Kind::Enter {
                3
            } else if special {
                1
            } else {
                0
            };
            let dark = is_pressed || key.kind == Kind::Enter || lock;
            let fg = if dark {
                3
            } else if key.kind == Kind::Shift && k.shift == 1 {
                2
            } else if special {
                1
            } else {
                0
            };
            let label: String = match key.kind {
                Kind::Space => String::new(),
                Kind::Char if k.shift > 0 => k.face(first(key.value)).to_string(),
                _ => key.label.to_string(),
            };
            let icon = match key.kind {
                Kind::Shift => ic.get_shift(),
                Kind::Back => ic.get_backspace(),
                Kind::Enter => ic.get_keyboard_return(),
                _ => slint::Image::default(),
            };
            let font = kh * if label.chars().count() > 1 { 0.30 } else { 0.42 };
            caps.push(KeyCap {
                x: kx,
                y: ky,
                w: kw,
                h: kh,
                label: label.into(),
                icon,
                style,
                fg,
                alpha: a * if id.0 { d * d } else { 1.0 }, // the numpad fades in as the keyboard docks
                font: font.max(8.0),
                focus,
            });
        }
        if k.keys.row_count() == caps.len() {
            for (i, c) in caps.into_iter().enumerate() {
                k.keys.set_row_data(i, c);
            }
        } else {
            k.keys.set_vec(caps);
        }
        // key preview / accent popup
        let mut pops = Vec::new();
        for t in k.touches.values() {
            let T::Key { key, rect: (kx, ky, kw, kh), popup, sel, .. } = t else { continue };
            if key.kind != Kind::Char {
                continue;
            }
            let items: Vec<char> = popup.clone().unwrap_or_else(|| vec![k.face(first(key.value))]);
            let cell = if popup.is_some() { kh * 0.9 } else { kw * 1.25 };
            let n = items.len() as f32;
            let (pw, ph) = (n * cell, kh * 1.15);
            let px = (kx + kw / 2.0 - pw / 2.0).clamp(4.0, (self.size.0 - pw - 4.0).max(4.0));
            pops.push(KeyPopup {
                x: px,
                y: ky - ph - 8.0,
                w: pw,
                h: ph,
                cell,
                items: Rc::new(VecModel::from(
                    items
                        .iter()
                        .map(|c| slint::SharedString::from(c.to_string()))
                        .collect::<Vec<_>>(),
                ))
                .into(),
                sel: if popup.is_some() { *sel as i32 } else { -1 },
            });
        }
        // the focused key's alternates (TV: OK held)
        if let (Some((items, sel)), Some(f)) = (&k.nav.popup, k.nav.focus) {
            if let Some((_, _, (kx, ky, kw, kh))) =
                self.layout((x, y, w, h)).into_iter().find(|(_, id, _)| *id == f)
            {
                let cell = kh * 0.9;
                let (pw, ph) = (items.len() as f32 * cell, kh * 1.15);
                let px = (kx + kw / 2.0 - pw / 2.0).clamp(4.0, (self.size.0 - pw - 4.0).max(4.0));
                let it: Vec<slint::SharedString> =
                    items.iter().map(|c| c.to_string().into()).collect();
                pops.push(KeyPopup {
                    x: px,
                    y: ky - ph - 8.0,
                    w: pw,
                    h: ph,
                    cell,
                    items: Rc::new(VecModel::from(it)).into(),
                    sel: *sel as i32,
                });
            }
        }
        k.popups.set_vec(pops);
    }

    // ---- touch
    pub fn kbd_touch(&mut self, t: Touch) {
        if !self.kbd.visible {
            return;
        }
        match t {
            Touch::Down { id, x, y } => {
                self.kbd.pos.insert(id, (x, y));
                self.t_down(id, x, y);
            }
            Touch::Move { id, x, y } => {
                self.kbd.pos.insert(id, (x, y));
                self.t_move(id, x, y);
            }
            Touch::Up { id } => {
                let (x, y) = self.kbd.pos.remove(&id).unwrap_or((0.0, 0.0));
                self.t_up(id, x, y, false);
            }
            Touch::Cancel => {
                let ids: Vec<(i32, (f32, f32))> = self.kbd.pos.drain().collect();
                for (id, (x, y)) in ids {
                    self.t_up(id, x, y, true);
                }
            }
        }
    }

    fn t_down(&mut self, tid: i32, x: f32, y: f32) {
        let (rx, ry, rw, _) = self.kbd.rect();
        if y < ry + HANDLE {
            if tv() {
                return; // docked only
            }
            if x > rx + rw - 80.0 {
                self.kbd.touches.insert(tid, T::Hide);
            } else {
                self.kbd.touches.insert(tid, T::Drag);
                self.kbd.drag = Some(DragS {
                    tid,
                    x0: x,
                    y0: y,
                    moved: false,
                    gx: (x - rx) / rw.max(1.0),
                    gy: y - ry,
                    pos: (rx, ry),
                });
            }
            return;
        }
        let Some((key, id, rect)) = self.key_at(x, y) else { return };
        self.kbd.gen += 1;
        let gen = self.kbd.gen;
        self.kbd.touches.insert(tid, T::Key { key, id, rect, popup: None, sel: 0, gen });
        if key.kind == Kind::Back {
            self.type_key(kbd::KEY_BACKSPACE, 0);
            slint::Timer::single_shot(REPEAT.0, move || {
                with(|sh| sh.repeat_back(tid, gen));
            });
        } else if key.kind == Kind::Char && !kbd::alternates(first(key.value)).is_empty() {
            slint::Timer::single_shot(LONG, move || {
                with(|sh| sh.open_popup(tid, gen));
            });
        }
        self.kbd_render();
    }

    fn repeat_back(&mut self, tid: i32, gen: u64) {
        if !matches!(self.kbd.touches.get(&tid), Some(T::Key { gen: g, .. }) if *g == gen) {
            return;
        }
        self.type_key(kbd::KEY_BACKSPACE, 0);
        slint::Timer::single_shot(REPEAT.1, move || {
            with(|sh| sh.repeat_back(tid, gen));
        });
    }

    fn open_popup(&mut self, tid: i32, gen: u64) {
        let up = self.kbd.shift > 0;
        let Some(T::Key { key, popup, sel, gen: g, .. }) = self.kbd.touches.get_mut(&tid) else {
            return;
        };
        if *g != gen {
            return;
        }
        let base = first(key.value);
        let conv = |c: char| if up { kbd::upper(c) } else { c };
        let mut items = vec![conv(base)];
        items.extend(kbd::alternates(base).chars().map(conv));
        *popup = Some(items);
        *sel = 0;
        self.kbd_render();
    }

    fn t_move(&mut self, tid: i32, x: f32, y: f32) {
        match self.kbd.touches.get_mut(&tid) {
            Some(T::Drag) if self.kbd.drag.as_ref().is_some_and(|d| d.tid == tid) => {
                self.drag_move(x, y)
            }
            Some(T::Key { rect: (kx, _, kw, kh), popup: Some(items), sel, .. }) => {
                let n = items.len();
                let cell = *kh * 0.9;
                let first = *kx + *kw / 2.0 - n as f32 * cell / 2.0;
                *sel = (((x - first) / cell).floor().max(0.0) as usize).min(n - 1);
                self.kbd_render();
            }
            _ => {}
        }
    }

    fn drag_move(&mut self, x: f32, y: f32) {
        let (sw, sh) = self.size;
        let Some(d) = self.kbd.drag.as_mut() else { return };
        if !d.moved && (x - d.x0).hypot(y - d.y0) < 8.0 {
            return;
        }
        let first_move = !d.moved;
        d.moved = true;
        let (w, h) = (FLOAT_W, FLOAT_H);
        let nx = (x - d.gx * w).clamp(0.0, (sw - w).max(0.0));
        let ny = (y - d.gy).clamp(0.0, (sh - h).max(0.0));
        d.pos = (nx, ny);
        if first_move {
            self.kbd.docked = false; // picking it up undocks it
        }
        let k = &mut self.kbd;
        k.w.to(w, None, None);
        k.h.to(h, None, None);
        k.x.snap(nx, 0.0);
        k.y.snap(ny, 0.0);
        k.snap_hint = ny + h > sh - SNAP;
        self.kbd_render();
        self.animate();
    }

    fn t_up(&mut self, tid: i32, x: f32, y: f32, cancel: bool) {
        let Some(t) = self.kbd.touches.remove(&tid) else { return };
        match t {
            T::Hide => {
                let (rx, ry, rw, _) = self.kbd.rect();
                if !cancel && x > rx + rw - 80.0 && y < ry + HANDLE {
                    self.kbd_hide();
                }
            }
            T::Drag => {
                let d = self.kbd.drag.take();
                if let Some(d) = d.filter(|d| d.moved) {
                    if !cancel {
                        if self.kbd.snap_hint {
                            self.kbd.docked = true;
                            let r = self.dock_rect();
                            self.kbd_go(r, false);
                        } else {
                            self.kbd.fx = Some(d.pos.0);
                            self.kbd.fy = Some(d.pos.1);
                            let r = self.float_rect();
                            self.kbd_go(r, false);
                        }
                        let k = &self.kbd;
                        let num = |v: Option<f32>| {
                            v.and_then(|v| serde_json::Number::from_f64(v as f64))
                                .map(serde_json::Value::Number)
                                .unwrap_or(serde_json::Value::Null)
                        };
                        let _ = Settings::save([
                            ("kbd_docked".to_string(), serde_json::Value::Bool(k.docked)),
                            ("kbd_x".to_string(), num(k.fx)),
                            ("kbd_y".to_string(), num(k.fy)),
                        ]);
                    } else {
                        let r = self.target_rect();
                        self.kbd_go(r, false);
                    }
                }
                self.kbd.snap_hint = false;
            }
            T::Key { key, popup, sel, .. } if !cancel => self.press(key, popup, sel),
            T::Key { .. } => {}
        }
        if self.kbd.visible {
            self.kbd_render();
        }
    }

    // ---- typing
    fn type_key(&self, code: u32, mods: u32) {
        if let Some(p) = &self.proto {
            p.tap(code, mods);
        }
    }

    fn type_char(&self, ch: char) {
        if let Some((code, mods)) = kbd::keys_for(ch) {
            self.type_key(code, mods);
        }
    }

    fn press(&mut self, key: kbd::Key, popup: Option<Vec<char>>, sel: usize) {
        match key.kind {
            Kind::Char => {
                let ch = popup
                    .and_then(|p| p.get(sel).copied())
                    .unwrap_or_else(|| self.kbd.face(first(key.value)));
                self.type_char(ch);
                if self.kbd.shift == 1 {
                    self.kbd.shift = 0;
                }
            }
            Kind::Space => {
                self.type_key(kbd::KEY_SPACE, 0);
                if self.kbd.shift == 1 {
                    self.kbd.shift = 0;
                }
            }
            Kind::Enter => self.type_key(kbd::KEY_ENTER, 0),
            Kind::Back => {}
            Kind::Shift => {
                let now = Instant::now();
                let k = &mut self.kbd;
                k.shift = match k.shift {
                    2 => 0,
                    1 if now - k.shift_at < Duration::from_millis(400) => 2, // double tap: caps lock
                    1 => 0,
                    _ => 1,
                };
                k.shift_at = now;
            }
            Kind::Mode => {
                self.kbd.layer = kbd::layer(key.value).name;
                self.kbd.shift = 0;
            }
        }
    }

    pub fn kbd_state(&self) -> String {
        let k = &self.kbd;
        let (x, y, w, h) = k.rect();
        let touches: Vec<String> = k
            .touches
            .iter()
            .map(|(id, t)| {
                format!(
                    "{id}:{}",
                    match t {
                        T::Hide => "hide",
                        T::Drag => "drag",
                        T::Key { .. } => "key",
                    }
                )
            })
            .collect();
        format!(
            "kbd visible {} docked {} rect [{}, {}, {}, {}] layer {} shift {} touches [{}] drag {}\n",
            k.visible,
            k.docked,
            x.round(),
            y.round(),
            w.round(),
            h.round(),
            k.layer,
            k.shift,
            touches.join(", "),
            k.drag.as_ref().map(|d| format!("moved={}", d.moved)).unwrap_or_else(|| "none".into())
        )
    }
}
