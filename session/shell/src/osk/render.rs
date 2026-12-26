//! The keyboard as keyboard.slint draws it: key caps, previews, input region.
use super::*;
use crate::{clamp01, KeyCap, KeyPopup};
use slint::Model;
use taunus_core::motion::lerp;

impl Shell {
    pub(super) fn kbd_update_input(&self) {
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

    pub(super) fn kbd_render(&mut self) {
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
                // the numpad fades in as the keyboard docks
                alpha: a * if id.0 { d * d } else { 1.0 },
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
        self.kbd_render_popups((x, y, w, h));
    }

    /// The key preview and the accent popups.
    pub(super) fn kbd_render_popups(&self, (x, y, w, h): Rect) {
        let k = &self.kbd;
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
}
