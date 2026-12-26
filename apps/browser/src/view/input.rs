//! Input from the WebView element, on its way to the compositor.
use super::WebView;
use crate::compositor::{Cmd, Phase};

impl WebView {
    pub fn resize(&self, w: f32, h: f32) {
        let s = (w.round() as i32, h.round() as i32);
        if s != self.0.size.get() && s.0 > 0 && s.1 > 0 {
            self.0.size.set(s);
            let _ = self.0.cmd.send(Cmd::Resize(s.0, s.1));
        }
    }

    /// kind: 0 down, 1 up, 2 drag, 3 cancel, 4 hover; button: 0 left/finger, 1 right, 2 middle
    pub fn pointer(&self, kind: i32, button: i32, x: f32, y: f32) {
        let (x, y) = (x as f64, y as f64);
        let c = &self.0.cmd;
        if button != 0 && (kind == 0 || kind == 1) {
            let _ = c.send(Cmd::Button(if button == 1 { 0x111 } else { 0x112 }, kind == 0, x, y));
            return;
        }
        let _ = match kind {
            0 => {
                self.0.pressed.set(true);
                c.send(Cmd::Touch(Phase::Down, x, y))
            }
            1 => {
                self.0.pressed.set(false);
                c.send(Cmd::Touch(Phase::Up, x, y))
            }
            2 if self.0.pressed.get() => c.send(Cmd::Touch(Phase::Move, x, y)),
            3 => {
                self.0.pressed.set(false);
                c.send(Cmd::Touch(Phase::Cancel, x, y))
            }
            _ => c.send(Cmd::Hover(x, y)),
        };
    }

    pub fn scroll(&self, x: f32, y: f32, dx: f32, dy: f32) {
        let _ = self.0.cmd.send(Cmd::Scroll(x as f64, y as f64, dx as f64, dy as f64));
    }

    /// A key from Slint (`KeyEvent.text`).
    pub fn key(&self, text: &str, pressed: bool) {
        if let Some(code) = special_key(text) {
            let mut m = self.0.mods.borrow_mut();
            if matches!(code, 29 | 97 | 56 | 125 | 126) {
                m.retain(|c| *c != code);
                if pressed {
                    m.push(code);
                }
            }
            let _ = self.0.cmd.send(Cmd::Key(code, pressed));
            return;
        }
        if !pressed || text.is_empty() {
            return;
        }
        let combo = !self.0.mods.borrow().is_empty();
        if combo {
            // ctrl/alt held: key presses, not text (ctrl+c, ctrl+l, …)
            for ch in text.chars() {
                if let Some((code, _)) = taunus_kbd::keys_for(ch.to_ascii_lowercase()) {
                    let _ = self.0.cmd.send(Cmd::Key(code, true));
                    let _ = self.0.cmd.send(Cmd::Key(code, false));
                }
            }
        } else {
            let _ = self.0.cmd.send(Cmd::Text(text.to_string()));
        }
    }

    /// Text from an input method.
    pub fn text(&self, text: &str) {
        let _ = self.0.cmd.send(Cmd::Text(text.to_string()));
    }
}

/// Slint's key text for non-printing keys → evdev code.
fn special_key(t: &str) -> Option<u32> {
    Some(match t {
        "\u{8}" => 14,
        "\t" => 15,
        "\n" | "\r" => 28,
        "\u{1b}" => 1,
        "\u{7f}" => 111,
        "\u{10}" => 42,
        "\u{15}" => 54,
        "\u{11}" => 29,
        "\u{16}" => 97,
        "\u{12}" => 56,
        "\u{13}" => 100,
        "\u{17}" => 125,
        "\u{18}" => 126,
        "\u{F700}" => 103,
        "\u{F701}" => 108,
        "\u{F702}" => 105,
        "\u{F703}" => 106,
        "\u{F727}" => 110,
        "\u{F729}" => 102,
        "\u{F72B}" => 107,
        "\u{F72C}" => 104,
        "\u{F72D}" => 109,
        _ => return None,
    })
}
