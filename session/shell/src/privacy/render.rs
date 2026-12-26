//! The pill as shell.slint draws it, and the area that takes its touches.
use super::{Backdrop, BAR, DOT, GAP, PAD, ROW_H, W0};
use crate::{clamp01, Mark, Shell};
use slint::{Color, ComponentHandle, VecModel};
use std::rc::Rc;

pub(super) fn rgb(c: u32) -> Color {
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color::from_rgb_u8(f(a.red(), b.red()), f(a.green(), b.green()), f(a.blue(), b.blue()))
}

impl Shell {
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
}
