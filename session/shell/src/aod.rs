//! Always-on display: when the screen turns off (and it is enabled in Settings › Display), a clock
//! on black (or the dimmed wallpaper) at low brightness instead of a dark screen. A tap brings the
//! screen back.
//!
//! The change is animated both ways by one spring (`p`: 0 = screen on, 1 = always-on): the
//! background darkens, the backlight follows, and when the home screen is underneath, the home
//! clock glides to the middle (and back).
use crate::Shell;
use slint::ComponentHandle;
use taunus_core::motion::{lerp, Spring};
use taunus_core::settings::{Settings, AOD_LIGHT};
use taunus_nav::State;

pub struct Aod {
    p: Spring,
    /// showing (or on the way in / out)
    pub active: bool,
    /// the screen comes back when `p` reaches 0
    leaving: bool,
    /// backlight to return to, and the always-on level
    light_from: f32,
    light_to: f32,
    last_light: f32,
    minute: u32,
}

impl Aod {
    /// The backlight level of the normal screen (what to return to).
    pub fn light_from(&self) -> f32 {
        self.light_from
    }
}

impl Aod {
    pub fn new() -> Aod {
        Aod {
            p: Spring::new(0.0, 0.55, 1.0, 0.002),
            active: false,
            leaving: false,
            light_from: 1.0,
            light_to: 0.08,
            last_light: -1.0,
            minute: 0,
        }
    }
}

impl Shell {
    pub fn setup_aod(&mut self) {
        self.w.aod.on_wake(|| crate::later(|sh| sh.screen_on()));
    }

    /// Screen off with the always-on display (instead of the blackout). Called after Ev::ScreenOff.
    pub fn aod_enter(&mut self, light: f32) {
        let s = Settings::load().aod();
        let ui = &self.w.aod;
        ui.set_show_date(s.date);
        ui.set_clock_size(s.clock as i32);
        ui.set_wallpaper(s.wallpaper);
        // from home the clock glides; over an app it fades in
        let homeward = self.nav.under == State::Home && !self.lock.locked;
        let playing = homeward && self.media.open;
        // the screen is locked already: the clock comes from where the lock screen has it
        let from_lock = self.lock.locked && !self.w.lock.get_veiled();
        // the lock screen goes up first, unseen (the home screen shows through it while the clock
        // glides); the always-on display maps after it, so it is on top without restacking
        if !self.lock.locked && Settings::load().lock_on_screen_off() {
            self.w.lock.set_veiled(true);
            self.lock_now();
            if !self.lock.locked {
                self.w.lock.set_veiled(false);
            }
        }
        let ui = &self.w.aod;
        ui.set_homeward(homeward);
        ui.set_playing(playing);
        ui.set_lockward(from_lock);
        if from_lock {
            ui.set_lock_x(self.w.lock.get_clock_x());
            ui.set_lock_y(self.w.lock.get_clock_y());
        }
        self.w.lock.set_clock_away(from_lock);
        self.w.home.set_clock_away(homeward);
        let a = &mut self.aod;
        a.active = true;
        a.leaving = false;
        a.light_from = light;
        a.light_to = AOD_LIGHT[s.light].min(light.max(0.01));
        a.last_light = -1.0;
        a.p.to(1.0, None, None);
        ui.set_p(a.p.value);
        let _ = ui.show();
        crate::keys::keys_soon();
        crate::raise(ui.window());
        self.raise_privacy_soon();
        self.animate();
    }

    /// Tap or alarm: back to the screen. Called after Ev::ScreenOn; true if the always-on display
    /// handles it.
    pub fn aod_leave(&mut self) -> bool {
        if !self.aod.active {
            return false;
        }
        // the lock screen shows from now on, under the fading clock
        self.w.lock.set_veiled(false);
        self.w.aod.set_dark(false);
        let locked = self.lock.locked;
        let homeward = self.nav.under == State::Home && !locked;
        // the glide needs both ends: switching mode mid-way would jump, so only switch at the far
        // end (passcode next: the clock glides to the lock screen's clock; else home's, else it
        // just fades)
        if self.aod.p.value > 0.98 {
            let ui = &self.w.aod;
            ui.set_homeward(homeward);
            ui.set_playing(homeward && self.media.open);
            ui.set_lockward(locked);
            if locked {
                ui.set_lock_x(self.w.lock.get_clock_x());
                ui.set_lock_y(self.w.lock.get_clock_y());
            }
        }
        self.w.lock.set_clock_away(self.w.aod.get_lockward());
        self.w.home.set_clock_away(self.w.aod.get_homeward());
        self.aod.leaving = true;
        self.aod.p.to(0.0, Some(0.42), None);
        self.animate();
        true
    }

    pub fn aod_step(&mut self, dt: f32) -> bool {
        if !self.aod.active {
            return false;
        }
        let a = &mut self.aod;
        a.p.step(dt);
        let p = a.p.value;
        self.w.aod.set_p(p);
        // the backlight follows the picture (perceived brightness is about the square root)
        let e = p.clamp(0.0, 1.0);
        let l = lerp(a.light_from.sqrt(), a.light_to.sqrt(), e).powi(2);
        if (l - a.last_light).abs() > 0.004 || (a.p.settled() && l != a.last_light) {
            a.last_light = l;
            self.backlight.set(l);
        }
        if !self.aod.p.settled() {
            return true;
        }
        if self.aod.leaving {
            self.aod.active = false;
            self.aod.leaving = false;
            self.backlight.set(self.aod.light_from.max(0.1));
            let _ = self.w.aod.hide();
            crate::keys::keys_soon();
            self.w.home.set_clock_away(false);
            // the lock screen's own clock is exactly where the always-on display's ended
            self.w.lock.set_clock_away(false);
            self.w.aod.set_lockward(false);
        }
        false
    }

    /// Once a minute while the screen is off: follow the schedule (always-on display ⇄ dark
    /// screen).
    pub fn aod_schedule(&mut self) {
        if self.nav.state != State::Off {
            return;
        }
        let s = Settings::load().aod();
        let want = s.shows_at(taunus_core::time::minute_of_day());
        if self.aod.active && !self.aod.leaving && !want {
            self.aod_sleep();
        } else if !self.aod.active && want && self.w.blackout.window().is_visible() {
            self.aod_from_dark(&s);
        }
    }

    /// Schedule over: the clock fades out, then the screen is dark as without the always-on
    /// display.
    fn aod_sleep(&mut self) {
        self.w.aod.set_dark(true);
        slint::Timer::single_shot(std::time::Duration::from_millis(1000), || {
            crate::with(|sh| {
                if !sh.aod.active || sh.aod.leaving || sh.nav.state != State::Off {
                    return;
                }
                sh.aod.active = false;
                sh.w.lock.set_veiled(false);
                sh.lock_for_screen_off();
                let _ = sh.w.blackout.show();
                crate::keys::keys_soon();
                crate::raise(sh.w.blackout.window());
                let _ = sh.w.aod.hide();
                crate::keys::keys_soon();
                sh.w.aod.set_dark(false);
                sh.w.home.set_clock_away(false);
                sh.w.lock.set_clock_away(false);
                sh.w.aod.set_lockward(false);
                sh.backlight.set(0.0);
            });
        });
    }

    /// Schedule begins while the screen is dark: the clock fades in (no glide: the screen was
    /// black).
    fn aod_from_dark(&mut self, s: &taunus_core::settings::Aod) {
        let ui = &self.w.aod;
        ui.set_show_date(s.date);
        ui.set_clock_size(s.clock as i32);
        ui.set_wallpaper(s.wallpaper);
        ui.set_homeward(false);
        ui.set_lockward(false);
        ui.set_dark(true);
        self.w.home.set_clock_away(false);
        self.w.lock.set_clock_away(false);
        let a = &mut self.aod;
        a.active = true;
        a.leaving = false;
        a.light_from = self.saved_light.unwrap_or(0.5);
        a.light_to = AOD_LIGHT[s.light].min(a.light_from.max(0.01));
        a.last_light = a.light_to;
        a.p = Spring::new(1.0, 0.55, 1.0, 0.002);
        ui.set_p(1.0);
        let _ = ui.show();
        crate::keys::keys_soon();
        crate::raise(ui.window());
        let _ = self.w.blackout.hide();
        crate::keys::keys_soon();
        self.backlight.set(a.light_to);
        self.raise_privacy_soon();
        // after the first black frame, so the fade runs
        slint::Timer::single_shot(std::time::Duration::from_millis(80), || {
            crate::with(|sh| {
                if sh.aod.active && !sh.aod.leaving {
                    sh.w.aod.set_dark(false);
                }
            });
        });
    }

    /// Once a minute: the clock moves a little (burn-in).
    pub fn aod_minute(&mut self) {
        self.aod.minute = self.aod.minute.wrapping_add(1);
        let m = self.aod.minute as f32;
        // a slow walk over a 24 × 16 px area
        self.w.aod.set_shift_x(((m * 2.399).sin() * 12.0).round());
        self.w.aod.set_shift_y(((m * 1.618).cos() * 8.0).round());
    }
}
