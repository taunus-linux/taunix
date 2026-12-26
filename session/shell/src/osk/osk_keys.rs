//! The on-screen keyboard by remote (TV only). While it is up the shell holds the input method's
//! keyboard grab (proto_grab.rs): the D-pad moves a highlight over the keys (wrapping along a row),
//! OK types the key (held: its alternates), Back leaves the text field. Any other key, a hardware
//! keyboard typing, hides the on-screen keyboard and goes on to the app. Child module of osk.rs.
use super::*;
use taunus_focus::pick::{self, Rect as R};
use taunus_focus::Dir;

/// OK held this long: the key's alternates.
const HOLD: Duration = Duration::from_millis(450);
/// D-pad and backspace held: first repeat, then every
const KEY_REPEAT: (Duration, Duration) = (Duration::from_millis(400), Duration::from_millis(70));

pub fn tv() -> bool {
    taunus_core::form::form_factor() == taunus_core::form::FormFactor::Tv
}

/// What a grabbed key means here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GrabKey {
    Move(Dir),
    Ok,
    Back,
    /// Shift, Ctrl, Alt, Super: typed on, the keyboard stays
    Modifier,
    /// anything else: a hardware keyboard is typing
    Other,
}

pub fn classify(code: u32) -> GrabKey {
    match code {
        103 => GrabKey::Move(Dir::Up),
        108 => GrabKey::Move(Dir::Down),
        105 => GrabKey::Move(Dir::Left),
        106 => GrabKey::Move(Dir::Right),
        28 | 96 | 352 | 353 => GrabKey::Ok,
        1 | 158 | 174 => GrabKey::Back,
        29 | 42 | 54 | 56 | 97 | 100 | 125 | 126 => GrabKey::Modifier,
        _ => GrabKey::Other,
    }
}

fn r((x, y, w, h): Rect) -> R {
    R::new(x, y, w, h)
}

/// Remote state of the keyboard.
#[derive(Default)]
pub struct KeyNav {
    /// the highlighted key
    pub focus: Option<KeyId>,
    /// OK is down on this key
    pub down: Option<KeyId>,
    /// the alternates of the focused key (OK held) and the chosen one
    pub popup: Option<(Vec<char>, usize)>,
    /// OK went down while the alternates were open: its release types the chosen one
    pick: bool,
    /// bumped on every press and release: stale repeat and hold timers stop
    gen: u64,
}

impl Shell {
    /// The keyboard came up on TV: take the keys, highlight the middle key.
    pub(super) fn osk_keys_begin(&mut self) {
        if let Some(p) = &self.proto {
            p.grab_keys(true);
        }
        let n = &mut self.kbd.nav;
        n.down = None;
        n.popup = None;
        if n.focus.is_none() {
            let (x, y, w, h) = self.target_rect();
            let keys = self.layout((x, y, w, h));
            let main: Vec<R> = keys
                .iter()
                .map(|(_, id, rc)| if id.0 { R::new(0.0, 0.0, 0.0, 0.0) } else { r(*rc) })
                .collect();
            let mid = R::new(x + w * 0.35, y + h * 0.4, 1.0, 1.0);
            self.kbd.nav.focus = pick::nearest(mid, &main).map(|i| keys[i].1);
        }
    }

    pub(super) fn osk_keys_end(&mut self) {
        if let Some(p) = &self.proto {
            p.grab_keys(false);
        }
        let n = &mut self.kbd.nav;
        n.gen += 1;
        n.down = None;
        n.popup = None;
        n.pick = false;
    }

    /// The focused key's flags for drawing: (highlighted, OK down on it).
    pub(super) fn osk_focus(&self, id: KeyId) -> (bool, bool) {
        let n = &self.kbd.nav;
        (n.focus == Some(id), n.down == Some(id))
    }

    /// A key from the grab.
    pub fn osk_grab_key(&mut self, code: u32, pressed: bool) {
        let up = self.kbd.visible && self.kbd.a.target > 0.0;
        let k = classify(code);
        if !up || matches!(k, GrabKey::Modifier) {
            if let Some(p) = &self.proto {
                p.pass_key(code, pressed);
            }
            return;
        }
        self.kbd.nav.gen += 1;
        let gen = self.kbd.nav.gen;
        match (k, pressed) {
            (GrabKey::Move(d), true) => {
                self.osk_move(d);
                slint::Timer::single_shot(KEY_REPEAT.0, move || {
                    with(|sh| sh.osk_repeat(gen, Some(d)));
                });
            }
            (GrabKey::Ok, true) => self.osk_ok_down(gen),
            (GrabKey::Ok, false) => self.osk_ok_up(),
            // with alternates open, Back only closes them
            (GrabKey::Back, true) if self.kbd.nav.popup.take().is_none() => {
                // the app's field stops editing, which also hides the keyboard; hiding here is
                // quicker
                self.type_key(kbd::KEY_ESC, 0);
                self.kbd_hide();
            }
            (GrabKey::Other, true) => {
                self.kbd_hide();
                if let Some(p) = &self.proto {
                    p.pass_key(code, true);
                }
            }
            (GrabKey::Other, false) => {
                if let Some(p) = &self.proto {
                    p.pass_key(code, false);
                }
            }
            _ => {}
        }
        if self.kbd.visible {
            self.kbd_render();
        }
    }

    /// A held D-pad key (`d`) or backspace (`None`) repeats until the next press or release.
    fn osk_repeat(&mut self, gen: u64, d: Option<Dir>) {
        if self.kbd.nav.gen != gen || !self.kbd.visible {
            return;
        }
        match d {
            Some(d) => self.osk_move(d),
            None => self.type_key(kbd::KEY_BACKSPACE, 0),
        }
        self.kbd_render();
        slint::Timer::single_shot(KEY_REPEAT.1, move || {
            with(|sh| sh.osk_repeat(gen, d));
        });
    }

    fn osk_move(&mut self, d: Dir) {
        if let Some((items, sel)) = &mut self.kbd.nav.popup {
            match d {
                Dir::Left => *sel = sel.saturating_sub(1),
                Dir::Right => *sel = (*sel + 1).min(items.len() - 1),
                _ => {}
            }
            return;
        }
        let keys = self.layout(self.target_rect());
        let rects: Vec<R> = keys.iter().map(|(_, _, rc)| r(*rc)).collect();
        let from = self.kbd.nav.focus.and_then(|f| keys.iter().position(|(_, id, _)| *id == f));
        let next = match from {
            Some(i) => pick::pick_wrap(rects[i], d, &rects),
            None => Some(0),
        };
        if let Some(i) = next {
            self.kbd.nav.focus = Some(keys[i].1);
        }
    }

    fn focused_key(&self) -> Option<(kbd::Key, KeyId)> {
        let f = self.kbd.nav.focus?;
        self.layout(self.target_rect())
            .into_iter()
            .find(|(_, id, _)| *id == f)
            .map(|(k, id, _)| (k, id))
    }

    fn osk_ok_down(&mut self, gen: u64) {
        if self.kbd.nav.down.is_some() {
            return; // a repeat
        }
        let Some((key, id)) = self.focused_key() else { return };
        self.kbd.nav.down = Some(id);
        if self.kbd.nav.popup.is_some() {
            self.kbd.nav.pick = true;
            return;
        }
        if key.kind == Kind::Back {
            self.type_key(kbd::KEY_BACKSPACE, 0);
            slint::Timer::single_shot(KEY_REPEAT.0, move || {
                with(|sh| sh.osk_repeat(gen, None));
            });
        } else if key.kind == Kind::Char && !kbd::alternates(first(key.value)).is_empty() {
            slint::Timer::single_shot(HOLD, move || {
                with(|sh| sh.osk_hold(gen));
            });
        }
    }

    fn osk_hold(&mut self, gen: u64) {
        if self.kbd.nav.gen != gen || self.kbd.nav.down.is_none() {
            return;
        }
        let Some((key, _)) = self.focused_key() else { return };
        let base = first(key.value);
        let conv = |c: char| if self.kbd.shift > 0 { kbd::upper(c) } else { c };
        let mut items = vec![conv(base)];
        items.extend(kbd::alternates(base).chars().map(conv));
        self.kbd.nav.popup = Some((items, 0));
        self.kbd_render();
    }

    fn osk_ok_up(&mut self) {
        let Some(down) = self.kbd.nav.down.take() else { return };
        if let Some((items, sel)) = self.kbd.nav.popup.clone() {
            // the alternates stay open after the hold; the next OK chooses
            if std::mem::take(&mut self.kbd.nav.pick) {
                if let Some(ch) = items.get(sel) {
                    self.type_char(*ch);
                }
                self.kbd.nav.popup = None;
                if self.kbd.shift == 1 {
                    self.kbd.shift = 0;
                }
            }
            return;
        }
        let Some((key, id)) = self.focused_key() else { return };
        if id != down {
            return;
        }
        let rect = self
            .layout(self.target_rect())
            .into_iter()
            .find(|(_, i, _)| *i == id)
            .map(|(_, _, rc)| rc);
        self.press(key, None, 0);
        // a layer switch: stay on the key nearest where the focus was
        let keys = self.layout(self.target_rect());
        if !keys.iter().any(|(k, i, _)| *i == id && k.label == key.label) {
            if let Some(rc) = rect {
                let rects: Vec<R> = keys.iter().map(|(_, _, rc)| r(*rc)).collect();
                self.kbd.nav.focus = pick::nearest(r(rc), &rects).map(|i| keys[i].1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        assert_eq!(classify(105), GrabKey::Move(Dir::Left));
        assert_eq!(classify(352), GrabKey::Ok);
        assert_eq!(classify(28), GrabKey::Ok);
        assert_eq!(classify(158), GrabKey::Back);
        assert_eq!(classify(42), GrabKey::Modifier);
        assert_eq!(classify(30), GrabKey::Other);
        assert_eq!(classify(14), GrabKey::Other);
    }
}
