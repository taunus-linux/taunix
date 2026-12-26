//! Where the keyboard is (floating or docked) and where each key sits in it.
use super::*;
use crate::{clamp01, PILL_HEIGHT};
use taunus_core::motion::lerp;

impl Shell {
    // ---- geometry
    pub(super) fn float_rect(&self) -> Rect {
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

    pub(super) fn dock_rect(&self) -> Rect {
        let (sw, sh) = self.size;
        (0.0, sh - DOCK_H, sw, DOCK_H)
    }

    pub(super) fn target_rect(&self) -> Rect {
        if self.kbd.docked {
            self.dock_rect()
        } else {
            self.float_rect()
        }
    }

    pub(super) fn kbd_go(&mut self, r: Rect, snap: bool) {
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
    pub(super) fn dockness(&self, w: f32) -> f32 {
        clamp01((w - FLOAT_W) / (self.size.0 - FLOAT_W).max(1.0))
    }

    /// Every key of the current layer laid out in the panel rect.
    pub(super) fn layout(&self, (x, y, w, h): Rect) -> Vec<(kbd::Key, KeyId, Rect)> {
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

    pub(super) fn key_at(&self, x: f32, y: f32) -> Option<(kbd::Key, KeyId, Rect)> {
        let g = GAP / 2.0;
        self.layout(self.kbd.rect()).into_iter().find(|(_, _, (kx, ky, kw, kh))| {
            kx - g <= x && x <= kx + kw + g && ky - g <= y && y <= ky + kh + g
        })
    }
}
