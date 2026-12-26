//! What a key does, typed through the virtual keyboard.
use super::*;
use std::time::{Duration, Instant};

impl Shell {
    // ---- typing
    pub(super) fn type_key(&self, code: u32, mods: u32) {
        if let Some(p) = &self.proto {
            p.tap(code, mods);
        }
    }

    pub(super) fn type_char(&self, ch: char) {
        if let Some((code, mods)) = kbd::keys_for(ch) {
            self.type_key(code, mods);
        }
    }

    pub(super) fn press(&mut self, key: kbd::Key, popup: Option<Vec<char>>, sel: usize) {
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
                    // double tap: caps lock
                    1 if now - k.shift_at < Duration::from_millis(400) => 2,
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
            "kbd visible {} docked {} rect [{}, {}, {}, {}] layer {} shift {} \
             touches [{}] drag {}\n",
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
