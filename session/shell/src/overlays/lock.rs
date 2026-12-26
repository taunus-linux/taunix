//! The lock screen. taunus-authd checks the passcode and counts the wrong ones.
use crate::{with, Shell};
use slint::ComponentHandle;
use std::time::{Duration, Instant};
use taunus_core::settings::Settings;
use taunus_i18n::t;

#[derive(Default)]
pub struct Lock {
    pub locked: bool,
    /// taunus-authd counts wrong codes; it said when it checks again
    pub until: Option<Instant>,
    code: String,
    checking: bool,
    timer: Option<slint::Timer>,
}

impl Shell {
    // ---- lock screen
    /// The screen goes off: lock, if Settings › Security says so.
    pub(crate) fn lock_for_screen_off(&mut self) {
        if Settings::load().lock_on_screen_off() {
            self.lock_now();
        }
    }

    pub fn lock_now(&mut self) {
        // unknown (the service is not up yet) locks too; lock_tick lets go once it says there is no
        // passcode
        if self.lock.locked || self.pc.none() {
            return;
        }
        self.lock.locked = true;
        self.kbd_hide();
        self.stage_dismiss();
        self.lock.code.clear();
        let ui = &self.w.lock;
        ui.set_length(self.pc.length() as i32);
        ui.set_filled(0);
        ui.set_wrong(false);
        ui.set_message("".into());
        self.lock_tick();
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            with(|sh| sh.lock_tick());
        });
        self.lock.timer = Some(t);
        let _ = self.w.lock.show();
        self.keys_update();
        self.raise_privacy_soon();
        eprintln!("taunus-shell: locked");
    }

    pub(super) fn unlock(&mut self) {
        self.companion_release();
        self.lock.locked = false;
        self.w.lock.set_veiled(false);
        self.lock.timer = None;
        let _ = self.w.lock.hide();
        self.keys_update();
        eprintln!("taunus-shell: unlocked");
    }

    pub(crate) fn lock_tick(&mut self) {
        if self.lock.locked && !self.lock.checking && self.pc.none() {
            self.unlock();
            return;
        }
        let ui = &self.w.lock;
        ui.set_length(self.pc.length() as i32);
        let wait = self
            .lock
            .until
            .map(|u| u.saturating_duration_since(Instant::now()))
            .unwrap_or_default();
        if !wait.is_zero() {
            ui.set_blocked(true);
            ui.set_message(t!("overlays.too-many", wait.as_secs() + 1).into());
        } else if ui.get_blocked() {
            ui.set_blocked(false);
            ui.set_message("".into());
        }
    }

    pub(super) fn lock_digit(&mut self, d: &str) {
        let l = &mut self.lock;
        if !l.locked || l.checking || l.until.is_some_and(|u| Instant::now() < u) {
            return;
        }
        let len = self.pc.length();
        let l = &mut self.lock;
        if l.code.len() >= len {
            return;
        }
        l.code.push_str(d);
        let ui = &self.w.lock;
        ui.set_wrong(false);
        if ui.get_message() == t!("lock.wrong-passcode") {
            ui.set_message("".into());
        }
        ui.set_filled(l.code.len() as i32);
        if l.code.len() == len {
            // PBKDF2 takes a moment: off the UI thread
            l.checking = true;
            let code = std::mem::take(&mut l.code);
            std::thread::spawn(move || {
                let v = crate::applock::Verdict::of(taunus_core::authd::check(&code));
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.lock_checked(v));
                });
            });
        }
    }

    pub(super) fn lock_checked(&mut self, v: crate::applock::Verdict) {
        use crate::applock::Verdict;
        self.lock.checking = false;
        self.pc.forget();
        let msg = match v {
            Verdict::Right(_) => return self.unlock(),
            Verdict::Refused(r) if r == "nopasscode" => return self.unlock(),
            Verdict::Wrong => t!("lock.wrong-passcode"),
            Verdict::Wait(secs) => {
                self.lock.until = Some(Instant::now() + Duration::from_secs(secs));
                String::new()
            }
            Verdict::Refused(r) => {
                eprintln!("taunus-shell: lock: auth service: {r}");
                t!("overlays.check-failed")
            }
        };
        let ui = &self.w.lock;
        ui.set_filled(0);
        ui.set_wrong(true);
        ui.set_message(msg.into());
        self.lock_tick();
    }

    pub(super) fn lock_back(&mut self) {
        if self.lock.checking {
            return;
        }
        self.lock.code.pop();
        self.w.lock.set_filled(self.lock.code.len() as i32);
    }
}
