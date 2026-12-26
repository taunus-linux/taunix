//! The cards: the swipe-up drag, opening and closing Recents, the springs' steps.
use super::{CardS, Mode, MORPH_PX, PITCH};
use crate::lifecycle::Key;
use crate::{clamp01, Shell};
use slint::ComponentHandle;
use std::time::{Duration, Instant};
use taunus_core::motion::Spring;
use wayland_client::backend::ObjectId;

impl Shell {
    pub(super) fn new_card(&mut self, id: &Key, slot: usize, m: f32) -> CardS {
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

    pub(super) fn stage_show(&mut self) {
        if !self.w.stage.window().is_visible() {
            let _ = self.w.stage.show();
        }
    }

    // ---- swipe-up (driven by the pill)
    pub(super) fn drag_begin(&mut self, front: Option<ObjectId>) {
        self.stage_reset();
        self.stage.mode = Mode::Drag;
        if let Some(f) = front {
            let c = self.new_card(&Key::Win(f), 0, 0.0);
            self.stage.cards.push(c);
        }
        self.stage_show();
        self.stage_render();
    }

    pub(super) fn drag_update(&mut self, dx: f32, dy: f32) {
        let p = clamp01(-dy / MORPH_PX);
        let st = &mut self.stage;
        let blend = st.blend_until.is_some_and(|t| Instant::now() < t);
        if !blend {
            st.blend_until = None;
        }
        // only the app's own card follows the finger (the other cards of a Recents that was just
        // left fade away)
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
    pub(super) fn drag_end(&mut self, home: bool, vy: f32) {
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

    /// The finger pulled the bar down again before it let go: Recents closes and the app card
    /// follows the finger again (the drag, as before the hold).
    pub(super) fn stage_back_to_drag(&mut self, front: Option<ObjectId>) {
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

    pub(super) fn reflow(&mut self) {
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
}
