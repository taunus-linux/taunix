//! Fingers on the keyboard: keys, held keys, dragging it around.
use super::*;
use crate::with;
use taunus_core::settings::Settings;
use taunus_wl::Touch;

impl Shell {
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

    pub(super) fn t_down(&mut self, tid: i32, x: f32, y: f32) {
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

    pub(super) fn repeat_back(&mut self, tid: i32, gen: u64) {
        if !matches!(self.kbd.touches.get(&tid), Some(T::Key { gen: g, .. }) if *g == gen) {
            return;
        }
        self.type_key(kbd::KEY_BACKSPACE, 0);
        slint::Timer::single_shot(REPEAT.1, move || {
            with(|sh| sh.repeat_back(tid, gen));
        });
    }

    pub(super) fn open_popup(&mut self, tid: i32, gen: u64) {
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

    pub(super) fn t_move(&mut self, tid: i32, x: f32, y: f32) {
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

    pub(super) fn drag_move(&mut self, x: f32, y: f32) {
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

    pub(super) fn t_up(&mut self, tid: i32, x: f32, y: f32, cancel: bool) {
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
                        let saved = Settings::save([
                            ("kbd_docked".to_string(), serde_json::Value::Bool(k.docked)),
                            ("kbd_x".to_string(), num(k.fx)),
                            ("kbd_y".to_string(), num(k.fy)),
                        ]);
                        crate::report::check("saving the keyboard's place", saved);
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
}
