//! The pill's surface: where it sits, taps on it, folding it out.
use super::{window_width, Backdrop, Privacy, BAR, OPEN_FOR};
use crate::{privacy::corner_height, with, Shell};
use slint::ComponentHandle;
use std::time::Duration;
use taunus_wl::{Anchor, Touch};

impl Shell {
    pub fn setup_privacy(&mut self) {
        self.privacy_measure();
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
        self._timers.push(t);
        self.privacy_render();
    }

    /// The labels' size (it follows the text size and the font), and the window for it.
    pub fn privacy_measure(&mut self) {
        let (label_w, row_h) = (self.w.privacy.get_label_w(), self.w.privacy.get_row_h());
        if label_w > 10.0 {
            self.privacy.label_w = label_w;
        }
        self.privacy.row_h = row_h;
        self.privacy_place();
    }

    /// Size, edge and reserved strip of the layer surface for the current mode.
    pub(super) fn privacy_place(&self) {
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
                    s.size = (width, corner_height(pr.row_h));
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

    pub(super) fn privacy_press(&mut self, x: f32, y: f32) {
        let hit = |r| {
            let (rx, ry, rw, rh) = Privacy::touch_area(r);
            rx <= x && x <= rx + rw && ry <= y && y <= ry + rh
        };
        if self.privacy.home_rect().is_some_and(hit) {
            if self.privacy.open {
                self.privacy_fold();
            }
            if !self.in_setup() {
                self.go_home(false);
            }
            return;
        }
        let pill = self.privacy.rect();
        if pill.2 < 1.0 || !hit(pill) {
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
}
