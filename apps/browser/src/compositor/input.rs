//! The host's commands: touch, pointer, keys and text on their way to the client.
use super::state::St;
use super::surface::{geometry, neg, root};
use super::{Cmd, Phase};
use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::input::keyboard::FilterResult;
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, PointerHandle};
use smithay::input::touch::{DownEvent, MotionEvent as TouchMotion, UpEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER};

impl St {
    pub(super) fn cmd(&mut self, c: Cmd) {
        let time = self.time();
        match c {
            Cmd::Resize(w, h) => self.resize(w, h),
            Cmd::Touch(phase, x, y) => self.touch_at(phase, (x, y).into(), time),
            Cmd::Hover(x, y) => {
                self.move_pointer((x, y).into(), time).frame(self);
            }
            Cmd::Button(button, pressed, x, y) => {
                self.button_at(button, pressed, (x, y).into(), time)
            }
            Cmd::Scroll(x, y, dx, dy) => self.scroll_at((x, y).into(), dx, dy, time),
            Cmd::Key(code, pressed) => self.key(code, pressed, time),
            Cmd::Text(text) => self.enter_text(text),
            Cmd::Quit => self.quit = true,
            Cmd::Shown => self.shown(),
        }
    }

    /// The host has the picture on screen: the client may draw the next one.
    fn shown(&mut self) {
        self.waiting = None;
        let t = self.time();
        for cb in self.callbacks.drain(..) {
            cb.done(t);
        }
    }

    /// Moves the pointer to `p`; the caller ends the frame.
    fn move_pointer(&mut self, p: Point<f64, Logical>, time: u32) -> PointerHandle<St> {
        let focus = self.under(p);
        let pointer = self.pointer.clone();
        pointer.motion(
            self,
            focus,
            &MotionEvent { location: p, serial: SERIAL_COUNTER.next_serial(), time },
        );
        pointer
    }

    /// The topmost surface at `p`, with its origin.
    fn under(&self, p: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        for (s, at, (w, h)) in self.popup_at.iter().rev() {
            let r = Rectangle::new(*at, (*w, *h).into());
            if r.to_f64().contains(p) {
                return Some((s.clone(), at.to_f64()));
            }
        }
        let t = self.toplevel.as_ref()?;
        let g = geometry(t.wl_surface());
        Some((t.wl_surface().clone(), neg(g.loc).to_f64()))
    }

    /// A tap outside open popups closes them (like a click outside a menu).
    fn dismiss_popups(&mut self, p: Point<f64, Logical>) {
        let inside = self
            .popup_at
            .iter()
            .any(|(_, at, (w, h))| Rectangle::new(*at, (*w, *h).into()).to_f64().contains(p));
        if !inside {
            for pp in self.popups.drain(..) {
                pp.send_popup_done();
            }
        }
    }

    fn touch_at(&mut self, phase: Phase, p: Point<f64, Logical>, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        let slot = Some(0).into();
        let touch = self.touch.clone();
        match phase {
            Phase::Down => {
                self.dismiss_popups(p);
                let focus = self.under(p);
                self.touching = focus.clone();
                // keyboard follows the finger (text fields, the page)
                if let Some((s, _)) = &focus {
                    let top = root(s);
                    if self.keyboard.current_focus().as_ref() != Some(&top) {
                        self.focus_keyboard(top);
                    }
                }
                touch.down(self, focus, &DownEvent { slot, location: p, serial, time });
            }
            Phase::Move => {
                let focus = self.touching.clone();
                touch.motion(self, focus, &TouchMotion { slot, location: p, time });
            }
            Phase::Up => {
                touch.up(self, &UpEvent { slot, serial, time });
                self.touching = None;
            }
            Phase::Cancel => {
                touch.cancel(self);
                self.touching = None;
            }
        }
        touch.frame(self);
    }

    fn button_at(&mut self, button: u32, pressed: bool, p: Point<f64, Logical>, time: u32) {
        if pressed {
            self.dismiss_popups(p);
        }
        let pointer = self.move_pointer(p, time);
        let state = if pressed { ButtonState::Pressed } else { ButtonState::Released };
        pointer.button(
            self,
            &ButtonEvent { serial: SERIAL_COUNTER.next_serial(), time, button, state },
        );
        pointer.frame(self);
    }

    fn scroll_at(&mut self, p: Point<f64, Logical>, dx: f64, dy: f64, time: u32) {
        let pointer = self.move_pointer(p, time);
        // its own frame: GTK delivers only the motion of a frame that has both, and drops the
        // scroll
        pointer.frame(self);
        // Slint: positive delta = content moves down (wheel up); Wayland: positive = scroll down
        // as a mouse wheel: 15 px per notch (120 = one notch)
        let mut f = AxisFrame::new(time).source(AxisSource::Wheel);
        if dx != 0.0 {
            f = f.value(Axis::Horizontal, -dx).v120(Axis::Horizontal, (-dx * 8.0).round() as i32);
        }
        if dy != 0.0 {
            f = f.value(Axis::Vertical, -dy).v120(Axis::Vertical, (-dy * 8.0).round() as i32);
        }
        pointer.axis(self, f);
        pointer.frame(self);
    }

    fn key(&mut self, code: u32, pressed: bool, time: u32) {
        let kb = self.keyboard.clone();
        let state = if pressed { KeyState::Pressed } else { KeyState::Released };
        kb.input::<(), _>(
            self,
            (code + 8).into(),
            state,
            SERIAL_COUNTER.next_serial(),
            time,
            |_, _, _| FilterResult::Forward,
        );
    }

    fn enter_text(&mut self, text: String) {
        let focused = self.keyboard.current_focus();
        let ti = focused.as_ref().and_then(|s| {
            self.text_inputs.iter().find(|t| {
                t.id().same_client_as(&s.id()) && self.ti.get(&t.id()).is_some_and(|x| x.enabled)
            })
        });
        if let Some(t) = ti {
            t.commit_string(Some(text));
            t.done(self.ti[&t.id()].serial);
        } else {
            for c in text.chars() {
                self.type_char(c);
            }
        }
    }

    fn type_char(&mut self, c: char) {
        let Some((code, mods)) = taunus_kbd::keys_for(c) else { return };
        let mut held = vec![];
        if mods & taunus_kbd::SHIFT != 0 {
            held.push(42); // KEY_LEFTSHIFT
        }
        if mods & taunus_kbd::ALTGR != 0 {
            held.push(100); // KEY_RIGHTALT
        }
        for k in &held {
            self.cmd(Cmd::Key(*k, true));
        }
        self.cmd(Cmd::Key(code, true));
        self.cmd(Cmd::Key(code, false));
        for k in held.iter().rev() {
            self.cmd(Cmd::Key(*k, false));
        }
    }

    pub(super) fn focus_keyboard(&mut self, s: WlSurface) {
        let kb = self.keyboard.clone();
        kb.set_focus(self, Some(s.clone()), SERIAL_COUNTER.next_serial());
        for t in &self.text_inputs {
            if t.id().same_client_as(&s.id()) {
                t.enter(&s);
            }
        }
    }
}
