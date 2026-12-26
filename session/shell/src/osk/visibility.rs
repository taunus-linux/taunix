//! Showing and hiding the keyboard.
use super::*;
use crate::with;

impl Shell {
    // ---- show / hide
    pub fn kbd_show(&mut self) {
        self.kbd.hide_timer = None;
        if self.kbd.visible && self.kbd.a.target > 0.0 {
            return;
        }
        if self.proto.as_ref().is_some_and(|p| !p.can_type()) {
            eprintln!("taunus-shell: keyboard shown, but typing is unavailable");
        }
        let (tx, ty, tw, th) = self.target_rect();
        if !self.kbd.visible {
            self.kbd_go((tx, self.size.1, tw, th), true);
            self.kbd.a.snap(0.0, 0.0);
            self.kbd.visible = true;
            let _ = self.w.kbd.show();
        }
        self.kbd_go((tx, ty, tw, th), false);
        self.kbd.a.to(1.0, None, None);
        if tv() {
            self.osk_keys_begin();
        }
        self.kbd_render();
        self.animate();
    }

    pub fn kbd_hide(&mut self) {
        self.kbd.hide_timer = None;
        if !self.kbd.visible || self.kbd.a.target == 0.0 {
            return;
        }
        let k = &mut self.kbd;
        k.drag = None;
        k.touches.clear();
        k.layer = "abc";
        k.shift = 0;
        self.osk_keys_end();
        let (x, _, w, h) = self.kbd.rect();
        self.kbd_go((x, self.size.1, w, h), false);
        self.kbd.a.to(0.0, None, None);
        self.animate();
    }

    pub fn kbd_toggle(&mut self) {
        if self.kbd.visible && self.kbd.a.target > 0.0 {
            self.kbd_hide();
        } else {
            self.kbd_show();
        }
    }

    /// An app's text field got or lost focus.
    pub fn kbd_follow_text_input(&mut self, on: bool) {
        if on {
            // a hardware keyboard (or a remote session typing) makes the on-screen one pointless;
            // the pill still toggles it (TV: remotes often say they have letters; a keyboard's
            // first key hides it there)
            let hw = !tv() && taunus_core::hw::physical_keyboard_present();
            if hw || taunus_core::hw::remote_control_active() {
                return;
            }
            if !self.lock.locked
                && matches!(self.nav.state, taunus_nav::State::App | taunus_nav::State::Home)
            {
                self.kbd_show();
            }
        } else {
            let t = slint::Timer::default();
            t.start(slint::TimerMode::SingleShot, HIDE_DELAY, || {
                with(|sh| sh.kbd_hide());
            });
            self.kbd.hide_timer = Some(t);
        }
    }

    pub fn kbd_step(&mut self, dt: f32) -> bool {
        if !self.kbd.visible {
            return false;
        }
        let mut busy = false;
        for s in self.kbd.springs() {
            if !s.settled() {
                s.step(dt);
                busy = true;
            }
        }
        if !busy && self.kbd.a.target == 0.0 {
            self.kbd.visible = false;
            let _ = self.w.kbd.hide();
            return false;
        }
        self.kbd_render();
        busy
    }
}
