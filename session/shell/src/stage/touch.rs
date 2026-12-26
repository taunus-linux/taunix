//! Touches on the stage while the carousel is up: scroll, swipe a card away, tap.
use super::{Mode, Stage, PITCH};
use crate::{now_ms, Shell};
use taunus_core::motion::{project, rubber, Axis};
use taunus_core::settings::Settings;
use taunus_nav::Event as Ev;
use taunus_wl::Touch;

/// settings.json: a card has been swiped away once
pub(super) const SWIPED: &str = "recents_swiped";

/// The buttons below the cards.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pressed {
    Clear,
    Shot,
}

impl Shell {
    /// The button at (x, y), unless a card is in front of it.
    fn stage_button_at(&self, x: f32, y: f32) -> Option<Pressed> {
        let st = &self.stage;
        if st.hit.is_some() || st.live() == 0 {
            return None;
        }
        let on = |(rx, ry, rw, rh): (f32, f32, f32, f32)| {
            rx <= x && x <= rx + rw && ry <= y && y <= ry + rh
        };
        if on(Stage::shot_rect(self.size)) {
            Some(Pressed::Shot)
        } else if on(Stage::clear_rect(self.size)) {
            Some(Pressed::Clear)
        } else {
            None
        }
    }

    fn show_pressed(&self, on: Option<Pressed>) {
        self.w.stage.set_clear_pressed(on == Some(Pressed::Clear));
        self.w.stage.set_shot_pressed(on == Some(Pressed::Shot));
    }

    /// A card was swiped away: the hint has done its work.
    fn swipe_learnt(&self) {
        if self.w.stage.get_swipe_hint() {
            self.w.stage.set_swipe_hint(false);
            crate::report::check("settings", Settings::save([(SWIPED.into(), true.into())]));
        }
    }

    pub(super) fn stage_touch(&mut self, t: Touch) {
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
                let on = self.stage_button_at(x, y);
                self.show_pressed(on);
            }
            Touch::Move { x, y, .. } => {
                self.stage.trk.moved(x, y, ms);
                self.stage.last = (x, y);
                if self.stage.mode != Mode::Recents {
                    return;
                }
                if self.stage.trk.axis.is_some() {
                    self.show_pressed(None); // a drag, not a tap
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
                self.show_pressed(None);
                if self.stage.mode == Mode::Recents {
                    self.stage_release(x, y);
                }
            }
        }
    }

    pub(super) fn stage_release(&mut self, x: f32, y: f32) {
        let button = self.stage_button_at(x, y);
        let st = &self.stage;
        let (axis, vx, vy, cancelled) = (st.trk.axis, st.trk.vx, st.trk.vy, st.cancelled);
        let live = st.live();
        if axis.is_none() && !cancelled {
            // tap
            if button == Some(Pressed::Shot) {
                self.screenshot(true);
            } else if let Some(h) = st.hit.clone() {
                if self.fire(Ev::Select) {
                    self.select_key(&h);
                    self.stage_close(Some(h));
                }
            } else if button == Some(Pressed::Clear) {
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
                c.y.to(-self.size.1, Some(0.28), Some(vy * 1000.0));
                self.remove_key(&h);
                self.swipe_learnt();
                self.reflow();
            } else {
                c.y.to(0.0, Some(0.3), Some(vy * 1000.0));
            }
        }
        self.animate();
    }
}
