//! The swipe-up gesture and Recents. The pill (bottom edge) takes the finger; the stage (one
//! full-screen surface, mapped only while something is on it) draws the app shrinking into its
//! card under the finger and the carousel it turns into. Geometry comes from springs stepped in
//! `Shell::frame`, the cards are handed to Slint as plain rectangles.
use crate::lifecycle::Key;
use crate::{
    clamp01, now_ms, with, Card, Shell, HOLD_MIN_PX, HOLD_SPEED, HOLD_TIME, HOME_PROJECTED,
};
use slint::{ComponentHandle, Model, VecModel};
use std::rc::Rc;
use std::time::{Duration, Instant};
use taunus_core::motion::{lerp, project, rubber, Axis, Spring, Tracker};
use taunus_nav::Event as Ev;
use taunus_wl::Touch;
use wayland_client::backend::ObjectId;

pub const CARD_W: f32 = 640.0;
pub const CARD_H: f32 = 400.0;
pub const CARD_GAP: f32 = 36.0;
pub const PITCH: f32 = CARD_W + CARD_GAP;

#[path = "recents_keys.rs"]
mod recents_keys;
pub use recents_keys::RecentsFocus;
pub const MORPH_PX: f32 = 420.0;
/// Pulling the bar down this far (px) after Recents opened, finger still down, closes Recents again.
const REVERT_PX: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Idle,
    Drag,
    Recents,
    Closing,
}

pub struct CardS {
    pub id: Key,
    icon: slint::Image,
    tint: bool,
    name: String,
    m: Spring,
    x: Spring,
    y: Spring,
    gone: bool,
}

pub struct Stage {
    pub mode: Mode,
    dim: Spring,
    rec: Spring,
    fade: Spring,
    scroll: Spring,
    pub cards: Vec<CardS>,
    selected: Option<Key>,
    hit: Option<Key>,
    scroll0: f32,
    trk: Tracker,
    cancelled: bool,
    last: (f32, f32),
    /// reset once everything settled (drag released, recents closing)
    reset_when_settled: bool,
    /// after Recents was left by pulling the bar down again: the card follows the finger softly until then
    blend_until: Option<Instant>,
    model: Rc<VecModel<Card>>,
    /// keys: what has the focus in Recents (recents_keys.rs)
    kfocus: RecentsFocus,
}

impl Stage {
    pub fn new() -> Stage {
        Stage {
            mode: Mode::Idle,
            dim: Spring::new(0.0, 0.3, 1.0, 0.002),
            rec: Spring::new(0.0, 0.3, 1.0, 0.002),
            fade: Spring::new(1.0, 0.25, 1.0, 0.002),
            scroll: Spring::new(0.0, 0.35, 1.0, 0.5),
            cards: Vec::new(),
            selected: None,
            hit: None,
            scroll0: 0.0,
            trk: Tracker::default(),
            cancelled: false,
            last: (0.0, 0.0),
            reset_when_settled: false,
            blend_until: None,
            model: Rc::new(VecModel::default()),
            kfocus: RecentsFocus::default(),
        }
    }

    fn springs(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.dim, &mut self.rec, &mut self.fade, &mut self.scroll]
            .into_iter()
            .chain(self.cards.iter_mut().flat_map(|c| [&mut c.m, &mut c.x, &mut c.y]))
    }

    fn live(&self) -> usize {
        self.cards.iter().filter(|c| !c.gone).count()
    }

    fn rect(&self, c: &CardS, (w, h): (f32, f32)) -> (f32, f32, f32, f32) {
        let m = c.m.value;
        let (cw, ch) = (lerp(w, CARD_W, m), lerp(h, CARD_H, m));
        let cx = w / 2.0 + c.x.value - self.scroll.value;
        let cy = h / 2.0 - 22.0 * clamp01(m) + c.y.value;
        (cx - cw / 2.0, cy - ch / 2.0, cw, ch)
    }

    fn clear_rect((w, h): (f32, f32)) -> (f32, f32, f32, f32) {
        (w / 2.0 - 100.0, h / 2.0 + CARD_H / 2.0 + 60.0, 200.0, 54.0)
    }

    /// The screenshot button, right of "Clear all".
    fn shot_rect((w, h): (f32, f32)) -> (f32, f32, f32, f32) {
        (w / 2.0 + 100.0 + 16.0, h / 2.0 + CARD_H / 2.0 + 60.0, 54.0, 54.0)
    }

    fn card_at(&self, x: f32, y: f32, size: (f32, f32)) -> Option<Key> {
        let mut v: Vec<&CardS> = self.cards.iter().filter(|c| !c.gone).collect();
        v.sort_by(|a, b| {
            (a.x.value - self.scroll.value).abs().total_cmp(&(b.x.value - self.scroll.value).abs())
        });
        v.into_iter()
            .find(|c| {
                let (cx, cy, w, h) = self.rect(c, size);
                cx <= x && x <= cx + w && cy <= y && y <= cy + h
            })
            .map(|c| c.id.clone())
    }
}

/// The finger on the pill: a real touch (Tracker) or the scripted one (`--sim`).
#[derive(Clone, Copy, Default)]
struct Finger {
    dx: f32,
    dy: f32,
    vx: f32,
    vy: f32,
    axis: Option<Axis>,
    down: bool,
    cancelled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillState {
    Idle,
    Drag,
    Recents,
    /// swiping up while Recents is open: Home on release
    RecentsUp,
    Side,
    Ignore,
    /// swiping up while Now Playing is open: it shrinks into its chip (media.rs)
    Media,
}

pub struct Pill {
    p: Spring,
    state: PillState,
    moving: Instant,
    poll: Option<slint::Timer>,
    trk: Tracker,
    f: Finger,
    sim: bool,
    last: (f32, f32),
    /// the finger's travel (dy) when Recents opened or at its highest since: pulling down REVERT_PX from there goes back
    open_dy: f32,
}

impl Pill {
    pub fn new() -> Pill {
        Pill {
            p: Spring::new(0.0, 0.25, 1.0, 0.002),
            state: PillState::Idle,
            moving: Instant::now(),
            poll: None,
            trk: Tracker::default(),
            f: Finger::default(),
            sim: false,
            last: (0.0, 0.0),
            open_dy: 0.0,
        }
    }
}

impl Shell {
    pub fn setup_stage(&mut self) {
        self.w.stage.set_cards(self.stage.model.clone().into());
        if let Some(l) = crate::layer_of(self.w.stage.window()) {
            l.set_touch_handler(|t| {
                with(|sh| sh.stage_touch(t));
            });
        }
        if let Some(l) = crate::layer_of(self.w.pill.window()) {
            l.set_touch_handler(|t| {
                with(|sh| sh.pill_touch(t));
            });
        }
    }

    fn new_card(&mut self, id: &Key, slot: usize, m: f32) -> CardS {
        let app_id = self.key_app_id(id);
        let (icon, name) = self.app_look(&app_id);
        CardS {
            id: id.clone(),
            tint: app_id == taunus_core::SETTINGS_APP_ID || app_id == taunus_core::SETUP_APP_ID,
            icon,
            name,
            m: Spring::new(m, 0.32, 1.0, 0.002),
            x: Spring::new(slot as f32 * crate::stage::PITCH, 0.34, 1.0, 0.5),
            y: Spring::new(0.0, 0.3, 1.0, 0.5),
            gone: false,
        }
    }

    pub fn stage_reset(&mut self) {
        let st = &mut self.stage;
        st.mode = Mode::Idle;
        st.cards.clear();
        st.selected = None;
        st.reset_when_settled = false;
        st.blend_until = None;
        st.dim.snap(0.0, 0.0);
        st.rec.snap(0.0, 0.0);
        st.fade.snap(1.0, 0.0);
        st.scroll.snap(0.0, 0.0);
        st.model.set_vec(Vec::new());
        let _ = self.w.stage.hide();
    }

    pub fn stage_dismiss(&mut self) {
        self.stage_reset();
    }

    fn stage_show(&mut self) {
        if !self.w.stage.window().is_visible() {
            let _ = self.w.stage.show();
        }
    }

    // ---- swipe-up (driven by the pill)
    fn drag_begin(&mut self, front: Option<ObjectId>) {
        self.stage_reset();
        self.stage.mode = Mode::Drag;
        if let Some(f) = front {
            let c = self.new_card(&Key::Win(f), 0, 0.0);
            self.stage.cards.push(c);
        }
        self.stage_show();
        self.stage_render();
    }

    fn drag_update(&mut self, dx: f32, dy: f32) {
        let p = clamp01(-dy / MORPH_PX);
        let st = &mut self.stage;
        let blend = st.blend_until.is_some_and(|t| Instant::now() < t);
        if !blend {
            st.blend_until = None;
        }
        // only the app's own card follows the finger (the other cards of a Recents that was just left fade away)
        if let Some(c) = st.cards.first_mut() {
            if blend {
                c.m.to(p, Some(0.09), None);
                c.x.to(dx * 0.8, Some(0.09), None);
                c.y.to(0.0, Some(0.09), None);
            } else {
                c.m.snap(p, 0.0);
                c.x.snap(dx * 0.8, 0.0);
                c.y.snap(0.0, 0.0);
            }
        }
        let dim = if st.cards.is_empty() { 0.0 } else { p * 0.9 };
        if blend {
            st.dim.to(dim, Some(0.09), None);
            self.animate();
        } else {
            st.dim.snap(dim, 0.0);
        }
        self.stage_render();
    }

    /// home: the app flies into its card and fades; otherwise it grows back.
    fn drag_end(&mut self, home: bool, vy: f32) {
        let dm = -vy * 1000.0 / MORPH_PX;
        let st = &mut self.stage;
        for c in &mut st.cards {
            c.x.to(0.0, None, None);
            c.m.to(if home { 1.0 } else { 0.0 }, Some(0.3), Some(dm));
        }
        st.dim.to(0.0, Some(0.3), None);
        if home {
            st.fade.to(0.0, Some(0.26), None);
        }
        st.reset_when_settled = true;
        self.animate();
    }

    // ---- recents
    pub fn stage_open_recents(&mut self) {
        if self.stage.mode == Mode::Recents {
            return;
        }
        let order = self.recents_order();
        let old = if self.stage.mode == Mode::Drag && !self.stage.cards.is_empty() {
            Some(self.stage.cards.remove(0))
        } else {
            None
        };
        let fresh = self.stage.mode == Mode::Idle;
        let mut cards = Vec::new();
        let mut old = old;
        for (i, h) in order.iter().enumerate() {
            let mut c = match old.take() {
                Some(o) if i == 0 && &o.id == h => o,
                o => {
                    old = o;
                    self.new_card(h, i, if i == 0 { 0.75 } else { 1.0 })
                }
            };
            c.x.to(i as f32 * PITCH, None, None);
            c.y.to(0.0, None, None);
            c.m.to(1.0, None, None);
            cards.push(c);
        }
        let st = &mut self.stage;
        st.cards = cards;
        st.mode = Mode::Recents;
        st.selected = None;
        st.reset_when_settled = false;
        st.scroll.snap(0.0, 0.0);
        st.fade.snap(1.0, 0.0);
        if fresh {
            st.rec.snap(0.0, 0.0);
            st.dim.snap(0.0, 0.0);
        }
        st.dim.to(1.0, Some(0.3), None);
        st.rec.to(1.0, Some(0.3), None);
        self.stage_show();
        self.animate();
    }

    /// The finger pulled the bar down again before it let go: Recents closes and the app card follows the finger
    /// again (the drag, as before the hold).
    fn stage_back_to_drag(&mut self, front: Option<ObjectId>) {
        let own = front.map(Key::Win);
        let st = &mut self.stage;
        // the app's card first; the others fade with `rec` and are dropped when it is gone
        if let Some(i) = own.as_ref().and_then(|k| st.cards.iter().position(|c| &c.id == k)) {
            st.cards.swap(0, i);
        } else {
            st.cards.clear();
        }
        st.mode = Mode::Drag;
        st.selected = None;
        st.reset_when_settled = false;
        st.blend_until = Some(Instant::now() + Duration::from_millis(280));
        st.rec.to(0.0, Some(0.12), None);
        st.fade.snap(1.0, 0.0);
        for c in st.cards.iter_mut().skip(1) {
            c.x.to(c.x.value + if c.x.value >= 0.0 { 160.0 } else { -160.0 }, Some(0.15), None);
        }
        self.animate();
    }

    pub fn stage_close(&mut self, select: Option<Key>) {
        let st = &mut self.stage;
        if matches!(st.mode, Mode::Idle | Mode::Closing) {
            return;
        }
        st.mode = Mode::Closing;
        if let Some(c) = select.as_ref().and_then(|s| st.cards.iter_mut().find(|c| &c.id == s)) {
            c.m.to(0.0, Some(0.34), None);
        }
        st.dim.to(0.0, Some(0.3), None);
        st.rec.to(0.0, Some(0.3), None);
        st.fade.to(0.0, Some(if select.is_some() { 0.3 } else { 0.22 }), None);
        st.selected = select;
        st.reset_when_settled = true;
        self.animate();
    }

    /// The set of open windows changed (an app closed).
    pub fn stage_sync(&mut self) {
        if self.stage.mode != Mode::Recents {
            return;
        }
        let h = self.size.1;
        let alive: Vec<Key> =
            self.stage.cards.iter().map(|c| c.id.clone()).filter(|k| self.key_alive(k)).collect();
        for c in &mut self.stage.cards {
            if !c.gone && !alive.contains(&c.id) {
                c.gone = true;
                c.y.to(-h, None, None);
            }
        }
        self.reflow();
        if self.stage.cards.is_empty() {
            self.recents_emptied();
        }
    }

    fn reflow(&mut self) {
        let st = &mut self.stage;
        for (i, c) in st.cards.iter_mut().filter(|c| !c.gone).enumerate() {
            c.x.to(i as f32 * PITCH, None, None);
        }
        let lim = (st.live() as f32 - 1.0).max(0.0) * PITCH;
        if st.scroll.target > lim {
            st.scroll.to(lim, None, None);
        }
        self.animate();
    }

    /// One animation step; true while something still moves.
    pub fn stage_step(&mut self, dt: f32) -> bool {
        if self.stage.mode == Mode::Idle {
            return false;
        }
        let mut busy = false;
        for s in self.stage.springs() {
            if !s.settled() {
                s.step(dt);
                busy = true;
            }
        }
        // cards swiped away leave once they are off screen
        let before = self.stage.cards.len();
        self.stage.cards.retain(|c| !(c.gone && c.y.settled()));
        if self.stage.cards.len() != before {
            self.reflow();
            if self.stage.mode == Mode::Recents && self.stage.cards.is_empty() {
                self.recents_emptied();
            }
        }
        if self.stage.mode == Mode::Drag
            && self.stage.cards.len() > 1
            && self.stage.rec.value < 0.02
        {
            self.stage.cards.truncate(1);
        }
        if !busy && self.stage.reset_when_settled {
            self.stage_reset();
            return false;
        }
        self.stage_render();
        busy
    }

    pub fn stage_render(&mut self) {
        let st = &self.stage;
        if st.mode == Mode::Idle {
            return;
        }
        let size = self.size;
        let (fade, rec) = (clamp01(st.fade.value), clamp01(st.rec.value));
        // While the app's card is pulled (and while it settles back or into Recents) the app itself must not show
        // through: the card is solid from the first pixel of the pull and the area around it is the wallpaper. Only
        // with a snapshot to show (else the real app stays until Recents).
        let cover = match st.cards.first() {
            Some(c) if st.mode == Mode::Drag && self.key_thumb(&c.id).is_some() => {
                clamp01(c.m.value / 0.06)
            }
            _ => 0.0,
        };
        let scroll = st.scroll.value;
        let first = st.cards.first().map(|c| c.id.clone());
        let mut order: Vec<&CardS> = st.cards.iter().collect();
        // nearest the middle drawn last (on top), the selected card above all
        order.sort_by(|a, b| {
            let ka = -(a.x.value - scroll).abs()
                + if Some(&a.id) == st.selected.as_ref() { 1e6 } else { 0.0 };
            let kb = -(b.x.value - scroll).abs()
                + if Some(&b.id) == st.selected.as_ref() { 1e6 } else { 0.0 };
            ka.total_cmp(&kb)
        });
        let mut out = Vec::with_capacity(order.len());
        for c in order {
            let (x, y, w, h) = st.rect(c, size);
            let m = clamp01(c.m.value);
            let mut a =
                clamp01(m * 3.0).max(if Some(&c.id) == first.as_ref() { cover } else { 0.0 })
                    * fade;
            if Some(&c.id) != first.as_ref() && Some(&c.id) != st.selected.as_ref() {
                a *= rec;
            }
            a *= clamp01(1.0 + c.y.value / (size.1 * 0.45));
            let thumb = self.key_thumb(&c.id);
            let (focus, close_focus) = st
                .cards
                .iter()
                .position(|x| x.id == c.id)
                .map_or((false, false), |i| st.focus_flags(i));
            out.push(Card {
                x,
                y,
                w,
                h,
                radius: 30.0 * clamp01(m * 1.5),
                alpha: a,
                has_thumb: thumb.is_some(),
                thumb: thumb.unwrap_or_default(),
                icon: c.icon.clone(),
                icon_size: lerp(72.0, 112.0, m),
                name: c.name.clone().into(),
                tint: c.tint,
                head_alpha: if m > 0.55 { a * clamp01((m - 0.55) / 0.35) } else { 0.0 },
                focus,
                close_focus,
            });
        }
        let model = &st.model;
        if model.row_count() == out.len() {
            for (i, c) in out.into_iter().enumerate() {
                model.set_row_data(i, c);
            }
        } else {
            model.set_vec(out);
        }
        let ui = &self.w.stage;
        ui.set_dim(clamp01(st.dim.value).max(cover) * fade);
        ui.set_rec(rec);
        ui.set_recents(st.mode == Mode::Recents);
        ui.set_empty(st.live() == 0);
        ui.set_focus_row(st.focus_row());
    }

    // ---- touches while the carousel is up
    fn stage_touch(&mut self, t: Touch) {
        let ms = now_ms();
        match t {
            Touch::Down { x, y, .. } => {
                self.stage.trk.begin(x, y, ms);
                self.stage.cancelled = false;
                self.stage.last = (x, y);
                if self.stage.mode != Mode::Recents {
                    return;
                }
                let st = &mut self.stage;
                st.scroll.snap(st.scroll.value, 0.0); // catch the carousel mid-flight
                st.scroll0 = st.scroll.value;
                st.hit = st.card_at(x, y, self.size);
                if let Some(c) =
                    st.hit.as_ref().and_then(|h| st.cards.iter_mut().find(|c| &c.id == h))
                {
                    c.y.snap(c.y.value, 0.0);
                }
            }
            Touch::Move { x, y, .. } => {
                self.stage.trk.moved(x, y, ms);
                self.stage.last = (x, y);
                if self.stage.mode != Mode::Recents {
                    return;
                }
                let st = &mut self.stage;
                match st.trk.axis {
                    Some(Axis::X) => {
                        let lim = (st.live() as f32 - 1.0).max(0.0) * PITCH;
                        let v = st.scroll0 - st.trk.dx;
                        let v = if v < 0.0 {
                            -rubber(-v, 120.0)
                        } else if v > lim {
                            lim + rubber(v - lim, 120.0)
                        } else {
                            v
                        };
                        st.scroll.snap(v, 0.0);
                    }
                    Some(Axis::Y) => {
                        let dy = st.trk.dy;
                        if let Some(c) =
                            st.hit.as_ref().and_then(|h| st.cards.iter_mut().find(|c| &c.id == h))
                        {
                            c.y.snap(if dy < 0.0 { dy } else { rubber(dy, 70.0) }, 0.0);
                        }
                    }
                    None => {}
                }
                self.stage_render();
            }
            Touch::Up { .. } | Touch::Cancel => {
                if matches!(t, Touch::Cancel) {
                    self.stage.cancelled = true;
                }
                let (x, y) = self.stage.last;
                self.stage.trk.end(x, y, ms);
                if self.stage.mode == Mode::Recents {
                    self.stage_release(x, y);
                }
            }
        }
    }

    fn stage_release(&mut self, x: f32, y: f32) {
        let size = self.size;
        let st = &self.stage;
        let (axis, vx, vy, cancelled) = (st.trk.axis, st.trk.vx, st.trk.vy, st.cancelled);
        let live = st.live();
        if axis.is_none() && !cancelled {
            // tap
            let (cx, cy, cw, ch) = Stage::clear_rect(size);
            let (sx, sy, sw, sh) = Stage::shot_rect(size);
            if st.hit.is_none() && live > 0 && sx <= x && x <= sx + sw && sy <= y && y <= sy + sh {
                self.screenshot(true);
            } else if let Some(h) = st.hit.clone() {
                if self.fire(Ev::Select) {
                    self.select_key(&h);
                    self.stage_close(Some(h));
                }
            } else if live > 0 && cx <= x && x <= cx + cw && cy <= y && y <= cy + ch {
                self.clear_recents();
            } else if self.fire(Ev::Close) {
                self.stage_close(None);
            }
            return;
        }
        let hit = st.hit.clone();
        if axis == Some(Axis::X) || hit.is_none() {
            let st = &mut self.stage;
            let lim = live.saturating_sub(1) as f32;
            let proj = st.scroll.value + project(-vx, 0.998);
            let idx = (proj / PITCH).round().clamp(0.0, lim);
            st.scroll.to(idx * PITCH, None, Some(-vx * 1000.0));
        } else if let Some(h) = hit {
            let Some(c) = self.stage.cards.iter_mut().find(|c| c.id == h) else { return };
            if c.y.value + project(vy, 0.99) < -140.0 {
                c.gone = true;
                c.y.to(-size.1, Some(0.28), Some(vy * 1000.0));
                self.remove_key(&h);
                self.reflow();
            } else {
                c.y.to(0.0, Some(0.3), Some(vy * 1000.0));
            }
        }
        self.animate();
    }

    // ---- the pill
    fn pill_touch(&mut self, t: Touch) {
        if self.pill.sim || (self.pill_off && matches!(t, Touch::Down { .. })) {
            return;
        }
        let ms = now_ms();
        match t {
            Touch::Down { x, y, .. } => {
                self.pill.trk.begin(x, y, ms);
                self.pill.last = (x, y);
                self.pill_sync_finger(false);
                self.nav_begin();
            }
            Touch::Move { x, y, .. } => {
                self.pill.trk.moved(x, y, ms);
                self.pill.last = (x, y);
                self.pill_sync_finger(false);
                self.nav_move();
            }
            Touch::Up { .. } | Touch::Cancel => {
                let (x, y) = self.pill.last;
                self.pill.trk.end(x, y, ms);
                self.pill_sync_finger(matches!(t, Touch::Cancel));
                self.nav_end();
            }
        }
    }

    fn pill_sync_finger(&mut self, cancelled: bool) {
        let t = &self.pill.trk;
        self.pill.f = Finger {
            dx: t.dx,
            dy: t.dy,
            vx: t.vx,
            vy: t.vy,
            axis: t.axis,
            down: t.down,
            cancelled,
        };
    }

    fn pill_speed(&self) -> f32 {
        if self.pill.sim {
            self.pill.f.vx.hypot(self.pill.f.vy)
        } else {
            self.pill.trk.speed_now(now_ms())
        }
    }

    fn nav_begin(&mut self) {
        self.pill.state = PillState::Idle;
        self.pill.moving = Instant::now();
        self.pill.p.to(0.3, Some(0.12), None);
        self.animate();
    }

    fn nav_move(&mut self) {
        let f = self.pill.f;
        // Recents opened by holding, finger still on the bar: pulling it down again undoes that
        if self.pill.state == PillState::Recents && f.down && !f.cancelled {
            self.pill.open_dy = self.pill.open_dy.min(f.dy);
            if f.dy > self.pill.open_dy + REVERT_PX && self.fire(Ev::Close) {
                if self.fire(Ev::DragStart) {
                    self.pill.state = PillState::Drag;
                    let front = self.front();
                    self.stage_back_to_drag(front);
                    self.pill.moving = Instant::now();
                    let t = slint::Timer::default();
                    t.start(slint::TimerMode::Repeated, Duration::from_millis(25), || {
                        with(|sh| sh.nav_poll());
                    });
                    self.pill.poll = Some(t);
                } else {
                    self.pill.state = PillState::Ignore;
                    self.stage_close(None);
                }
            }
        }
        if self.pill.state == PillState::Idle && f.axis.is_some() {
            if f.axis == Some(Axis::Y) && f.dy < 0.0 && self.media_visible() {
                // like an app: the bar takes it away, home is under it
                self.pill.state = PillState::Media;
            } else if f.axis == Some(Axis::Y)
                && f.dy < 0.0
                && self.nav.state == taunus_nav::State::Recents
            {
                // pulling the bar up always goes Home, also from Recents
                self.pill.state = PillState::RecentsUp;
            } else if f.axis == Some(Axis::Y) && f.dy < 0.0 {
                if self.fire(Ev::DragStart) {
                    self.snapshot_front();
                    self.kbd_hide();
                    self.pill.state = PillState::Drag;
                    let front = self.front();
                    self.drag_begin(front);
                    let t = slint::Timer::default();
                    t.start(slint::TimerMode::Repeated, Duration::from_millis(25), || {
                        with(|sh| sh.nav_poll());
                    });
                    self.pill.poll = Some(t);
                } else {
                    self.pill.state = PillState::Ignore;
                }
            } else {
                self.pill.state =
                    if f.axis == Some(Axis::X) { PillState::Side } else { PillState::Ignore };
            }
        }
        if matches!(self.pill.state, PillState::Drag | PillState::RecentsUp | PillState::Media) {
            if self.pill.state == PillState::Drag {
                self.drag_update(f.dx, f.dy);
            }
            if self.pill.state == PillState::Media {
                self.media_drag(f.dy);
            }
            self.pill.p.snap(clamp01(-f.dy / 160.0), 0.0);
            self.w.pill.set_p(self.pill.p.value);
        }
    }

    /// Swipe up and hold: the finger slowed to a stop (or sits still) -> Recents.
    fn nav_poll(&mut self) {
        if self.pill.state != PillState::Drag || !self.pill.f.down {
            self.pill.poll = None;
            return;
        }
        let now = Instant::now();
        if self.pill_speed() > HOLD_SPEED {
            self.pill.moving = now;
        } else if -self.pill.f.dy > HOLD_MIN_PX
            && (now - self.pill.moving).as_secs_f32() > HOLD_TIME
            && self.fire(Ev::Hold)
        {
            self.pill.state = PillState::Recents;
            self.pill.open_dy = self.pill.f.dy;
            self.pill.p.to(0.0, Some(0.25), None);
            self.stage_open_recents();
            self.pill.poll = None;
        }
    }

    fn nav_end(&mut self) {
        self.pill.poll = None;
        self.pill.p.to(0.0, Some(0.28), None);
        self.animate();
        let f = self.pill.f;
        match self.pill.state {
            PillState::Drag => {
                if !f.cancelled && f.dy + project(f.vy, 0.998) < -HOME_PROJECTED {
                    self.fire(Ev::ReleaseHome);
                    self.go_home(true);
                    self.drag_end(true, f.vy);
                } else {
                    self.fire(Ev::ReleaseCancel);
                    self.drag_end(false, f.vy);
                }
            }
            PillState::RecentsUp => {
                if !f.cancelled && f.dy + project(f.vy, 0.998) < -HOME_PROJECTED {
                    self.go_home(false);
                }
            }
            PillState::Media => self.media_release(f.dy, f.vy, project(f.vy, 0.998), f.cancelled),
            PillState::Side if !f.cancelled => {
                if (f.dx + project(f.vx, 0.99)).abs() > 260.0 && f.vx.abs() > 0.3 {
                    self.quick_switch();
                }
            }
            _ => {}
        }
        self.pill.state = PillState::Idle;
    }

    pub fn pill_step(&mut self, dt: f32) -> bool {
        if self.pill.p.settled() {
            return false;
        }
        self.pill.p.step(dt);
        self.w.pill.set_p(self.pill.p.value.clamp(0.0, 1.2));
        true
    }

    /// Scripted finger for testing the gestures without touching: home | hold | cancel, then
    /// release after `hold` seconds of standing still.
    pub fn simulate(&mut self, what: &str, hold: f32) {
        let (travel, dur) = match what {
            "home" => (-420.0, 0.25),
            "hold" => (-230.0, 0.22),
            "cancel" => (-70.0, 0.3),
            _ => return,
        };
        self.pill.sim = true;
        self.pill.f = Finger { down: true, ..Default::default() };
        self.nav_begin();
        let t0 = Instant::now();
        let last = std::cell::Cell::new((0.0f32, t0));
        let timer = Rc::new(slint::Timer::default());
        let keep = timer.clone();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            let now = Instant::now();
            let el = (now - t0).as_secs_f32();
            let dy = travel * clamp01(el / dur);
            let (ldy, lt) = last.get();
            let vy = (dy - ldy) / ((now - lt).as_secs_f32() * 1000.0).max(1.0);
            last.set((dy, now));
            let finished = el >= dur + hold;
            with(|sh| {
                sh.pill.f.dy = dy;
                sh.pill.f.vy = vy;
                sh.pill.f.axis = Some(Axis::Y);
                sh.nav_move();
                if finished {
                    sh.pill.f.vy = if hold == 0.0 { travel / (dur * 1000.0) } else { 0.0 };
                    sh.pill.f.down = false;
                    sh.nav_end();
                    sh.pill.sim = false;
                }
            });
            if finished {
                keep.stop();
            }
        });
        // the timer keeps itself alive through the closure's Rc until it stops
        std::mem::forget(timer);
    }
}
