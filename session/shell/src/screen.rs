//! Screen off and on, and the stacking of what lies over everything.
use crate::*;

impl Shell {
    pub(super) fn screen_off(&mut self) {
        if !self.fire(Ev::ScreenOff) {
            return;
        }
        self.stage_dismiss();
        self.kbd_hide();
        self.applock_reset();
        self.launch_cancel();
        self.w.home.set_power_open(false);
        // while the always-on display is still fading out, the backlight is mid-way: the level to
        // come back to is the one it remembered, not the one on the way
        let light = if self.aod.active { self.aod.light_from() } else { self.backlight.get() };
        self.saved_light = Some(light);
        if Settings::load().aod().shows_at(taunus_core::time::minute_of_day()) {
            // the lock goes up under it once it is all the way in
            self.aod_enter(light);
            return;
        }
        self.lock_for_screen_off();
        let _ = self.w.blackout.show();
        crate::keys::keys_soon();
        self.raise_privacy_soon();
        slint::Timer::single_shot(Duration::from_millis(250), || {
            with(|sh| {
                if sh.nav.state == State::Off {
                    sh.backlight.set(0.0)
                }
            });
        });
    }

    pub fn screen_on(&mut self) {
        if !self.fire(Ev::ScreenOn) {
            return;
        }
        if self.aod_leave() {
            self.saved_light = None;
            return;
        }
        if let Some(l) = self.saved_light.take() {
            self.backlight.set(l.max(0.1));
        }
        let _ = self.w.blackout.hide();
        crate::keys::keys_soon();
    }

    /// Stacking of the overlays: lock screen over everything but the system bar; the blackout
    /// stays above both while it is up.
    pub fn raise_overlays(&self) {
        raise(self.w.auth.window());
        if self.lock.locked {
            raise(self.w.lock.window());
        }
        raise(self.w.code.window());
        if self.w.ring.window().is_visible() {
            raise(self.w.ring.window());
        }
        if self.aod.active && !self.w.ring.window().is_visible() {
            raise(self.w.aod.window());
        }
        raise(self.w.privacy.window());
        if self.lock.locked && !self.w.ring.window().is_visible() {
            raise(self.w.blackout.window());
        }
    }

    pub fn raise_privacy_soon(&self) {
        slint::Timer::single_shot(Duration::from_millis(60), || {
            with(|sh| raise(sh.w.privacy.window()));
        });
    }
}
