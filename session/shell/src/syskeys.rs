//! System keys: labwc runs `taunus-shell --key NAME` for Home, volume, mute and power from any
//! keyboard or remote, whatever has the focus (rc.xml). Also the apps' Back fallback (`back`) and
//! `vkey` for `tdt key`.
use crate::*;
use std::sync::Mutex;

/// Two Home presses closer than this: Recents.
const DOUBLE_HOME: Duration = Duration::from_millis(400);
const VOLUME_STEP: f32 = 0.06;

/// The second press of a double Home.
pub fn home_double(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|l| now.saturating_duration_since(l) < DOUBLE_HOME)
}

/// One volume step from `v`, on the 1 % grid.
pub fn volume_next(v: f32, up: bool) -> f32 {
    let d = if up { VOLUME_STEP } else { -VOLUME_STEP };
    (((v + d) * 100.0).round() / 100.0).clamp(0.0, 1.0)
}

/// Step the speaker volume (the device's buttons through taunus-hwd, and the volume keys). Blocks
/// on wpctl when the last step is old (someone else may have changed it): call it off the UI
/// thread.
pub fn volume_step(up: bool) -> f32 {
    static VOL: Mutex<(f32, Option<Instant>)> = Mutex::new((0.5, None));
    let mut s = VOL.lock().unwrap();
    if s.1.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
        s.0 = taunus_core::hw::volume_get();
    }
    s.0 = volume_next(s.0, up);
    s.1 = Some(Instant::now());
    taunus_core::hw::volume_set(s.0);
    s.0
}

impl Shell {
    /// `key NAME`
    pub fn system_key(&mut self, name: &str) {
        match name {
            "home" => self.home_key(),
            "volume-up" | "volume-down" => {
                let up = name == "volume-up";
                std::thread::spawn(move || {
                    let v = volume_step(up);
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|sh| sh.hw_event(overlays::HwEvent::Volume(v)));
                    });
                });
            }
            "mute" => {
                std::thread::spawn(|| {
                    let (muted, v) = hw::speaker_mute_toggle();
                    let _ = slint::invoke_from_event_loop(move || {
                        with(|sh| sh.speaker_muted(muted, v));
                    });
                });
            }
            "power" => self.hw_event(overlays::HwEvent::Power),
            _ => eprintln!("taunus-shell: unknown key {name:?}"),
        }
    }

    fn speaker_muted(&mut self, muted: bool, v: f32) {
        if self.nav.state == State::Off {
            return;
        }
        if muted {
            let ic = self.w.hud.global::<Icon>();
            self.hud_show(
                ic.get_volume_off(),
                &t!("overlays.volume"),
                &t!("overlays.speaker-muted"),
                Some(0.0),
            );
        } else {
            self.volume_hud(v);
        }
    }

    /// Home: wakes the screen; in an app goes home; on home starts over; twice quickly opens
    /// Recents. Nothing while locked, in Setup, or while a system question, the app-lock passcode
    /// or an alarm is up.
    pub fn home_key(&mut self) {
        if self.nav.state == State::Off {
            self.screen_on();
            return;
        }
        let blocked = self.lock.locked
            || self.in_setup()
            || self.w.dialog.window().is_visible()
            || self.w.auth.window().is_visible()
            || self.w.ring.window().is_visible();
        if blocked {
            return;
        }
        let now = Instant::now();
        let double = home_double(self.last_home, now);
        self.last_home = Some(now);
        match self.nav.state {
            State::Home if double => self.show_recents(),
            State::Home => self.home_reset(),
            _ => self.go_home(false),
        }
    }

    /// `open` and `settings` from a running app: remember it, so Back in the opened app returns
    /// there.
    pub fn note_opener(&mut self) {
        self.opener = if self.nav.state == State::App {
            self.front().and_then(|h| self.tops.get(&h)).map(|t| t.app_id.clone())
        } else {
            None
        };
    }

    /// `back`: an app had nothing left to go back to. To the app that opened it, if it still runs,
    /// else home.
    pub fn back_key(&mut self) {
        if self.nav.state != State::App || self.in_setup() || self.lock.locked {
            return;
        }
        let front = self.front().and_then(|h| self.tops.get(&h)).map(|t| t.app_id.clone());
        if let Some(o) = self.opener.take().filter(|o| Some(o) != front.as_ref()) {
            if let Some(h) = self.ordered().into_iter().find(|h| self.tops[h].app_id == o) {
                self.snapshot_front();
                if self.fire(Ev::QuickSwitch) {
                    self.activate(&h);
                }
                return;
            }
        }
        self.go_home(false);
    }

    /// `vkey CODE`: press and release an evdev key on the shell's virtual keyboard, as if typed
    /// (`tdt key`).
    pub fn virtual_key(&mut self, arg: &str) {
        let Ok(code) = arg.parse::<u32>() else { return };
        if let Some(p) = &self.proto {
            p.tap(code, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_home() {
        let t = Instant::now();
        assert!(!home_double(None, t));
        assert!(home_double(Some(t), t + Duration::from_millis(399)));
        assert!(!home_double(Some(t), t + Duration::from_millis(400)));
    }

    #[test]
    fn volume_steps() {
        assert_eq!(volume_next(0.5, true), 0.56);
        assert_eq!(volume_next(0.5, false), 0.44);
        assert_eq!(volume_next(0.97, true), 1.0);
        assert_eq!(volume_next(0.03, false), 0.0);
    }
}
