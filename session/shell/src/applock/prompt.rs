//! The passcode screen of the app lock: showing it, taking digits, acting on the verdict.
use super::{Pass, Pending, Verdict};
use crate::{with, Shell};
use slint::ComponentHandle;
use std::time::{Duration, Instant};
use taunus_companion_ipc::{ToLink, PAIR_PURPOSE};
use taunus_core::settings::APP_LOCK_APPS;
use taunus_i18n::t;

impl Shell {
    pub(super) fn auth_show(&mut self, key: String, then: Pending) {
        let name = APP_LOCK_APPS.iter().find(|(k, _)| *k == key).map(|(_, n)| match *n {
            "Browser" => t!("applock.browser"),
            n => n.to_string(),
        });
        let name = name.unwrap_or_else(|| self.app_look(&key).1);
        let pair = if let Pending::Pair(_, _, n) = &then { Some(n.clone()) } else { None };
        let flow = matches!(then, Pending::Flow(_));
        let reset = matches!(then, Pending::Reset);
        let attest = if let Pending::Attest(a) = &then { Some(a.clone()) } else { None };
        let root =
            if let Pending::Root(k, n) = &then { Some((k.clone(), n.clone())) } else { None };
        let icon = if reset {
            self.w.stage.global::<crate::Icon>().get_restart_alt()
        } else if root.is_some() {
            self.w.stage.global::<crate::Icon>().get_terminal()
        } else if attest.is_some() || pair.is_some() || flow {
            self.w.stage.global::<crate::Icon>().get_lock()
        } else {
            self.app_look(&key).0
        };
        let name = attest.as_ref().map(|a| a.who.clone()).unwrap_or(name);
        let name = root
            .as_ref()
            .map(|(_, n)| if n.is_empty() { t!("applock.computer") } else { n.clone() })
            .unwrap_or(name);
        let name = pair.clone().unwrap_or(name);
        // a phone's held keys do not reach a rooted-debugging question
        if root.is_some() {
            self.companion_release();
        }
        self.applock.pending = Some((key, then));
        self.applock.code.clear();
        self.kbd_hide();
        let ui = &self.w.auth;
        ui.set_app_name(name.into());
        let heading = if reset {
            t!("applock.factory-reset")
        } else if root.is_some() {
            t!("applock.rooted-debugging")
        } else if attest.is_some() || flow {
            t!("applock.confirm-you")
        } else if let Some(n) = &pair {
            t!("phone.pair-title", n)
        } else {
            String::new()
        };
        ui.set_heading(heading.into());
        let hint = match &root {
            Some((k, _)) => t!("applock.root-hint", taunus_core::rootdebug::fingerprint(k)),
            None if reset || attest.is_some() || pair.is_some() || flow => {
                t!("applock.enter-continue")
            }
            None => String::new(),
        };
        ui.set_hint(hint.into());
        ui.set_app_icon(icon);
        ui.set_length(self.pc.length() as i32);
        ui.set_filled(0);
        ui.set_wrong(false);
        ui.set_message("".into());
        ui.set_shown(false);
        self.auth_tick();
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            with(|sh| sh.auth_tick());
        });
        self.applock.timer = Some(t);
        let ui = &self.w.auth;
        let _ = ui.show();
        crate::raise(ui.window());
        self.keys_update();
        // fade in on the next frame (the window has to be up first)
        slint::Timer::single_shot(Duration::from_millis(16), || {
            with(|sh| sh.w.auth.set_shown(true));
        });
        self.raise_privacy_soon();
    }

    pub(crate) fn auth_hide(&mut self) {
        self.applock.pending = None;
        self.applock.timer = None;
        self.applock.code.clear();
        self.w.auth.set_shown(false);
        let _ = self.w.auth.hide();
        self.keys_update();
    }

    pub(crate) fn auth_cancel(&mut self) {
        if self.applock.checking {
            return;
        }
        let pending = self.applock.pending.take();
        if let Some((_, Pending::Attest(a))) = &pending {
            let _ = a.reply.send("denied".into());
        }
        if let Some((_, Pending::Pair(conn, ..))) = &pending {
            self.companion.send(ToLink::PairFailed { conn: *conn, reason: "declined".into() });
        }
        self.auth_hide();
        // it is in front: away with it
        if let Some((_, Pending::Front(_))) = pending {
            if !self.lock.locked {
                self.go_home(false);
            }
        }
    }

    pub(super) fn auth_tick(&mut self) {
        let ui = &self.w.auth;
        let wait = self
            .lock
            .until
            .map(|u| u.saturating_duration_since(Instant::now()))
            .unwrap_or_default();
        if !wait.is_zero() {
            ui.set_blocked(true);
            ui.set_message(t!("applock.too-many", wait.as_secs() + 1).into());
        } else if ui.get_blocked() {
            ui.set_blocked(false);
            ui.set_message("".into());
        }
    }

    pub(super) fn auth_digit(&mut self, d: &str) {
        let len = self.pc.length();
        let a = &mut self.applock;
        if a.pending.is_none() || a.checking || self.lock.until.is_some_and(|u| Instant::now() < u)
        {
            return;
        }
        if a.code.len() >= len {
            return;
        }
        a.code.push_str(d);
        let ui = &self.w.auth;
        ui.set_wrong(false);
        if ui.get_message() == t!("lock.wrong-passcode") {
            ui.set_message("".into());
        }
        ui.set_filled(a.code.len() as i32);
        if a.code.len() == len {
            a.checking = true;
            let code = std::mem::take(&mut a.code);
            // the auth service checks every code (and counts the wrong ones)
            let line = match &a.pending {
                Some((_, Pending::Attest(r))) => format!("attest {} {} {code}", r.purpose, r.nonce),
                Some((_, Pending::Root(key, _))) => format!("rootdebug on {code} {key}"),
                Some((_, Pending::Reset)) => format!("factory-reset {code}"),
                Some((_, Pending::Pair(_, nonce, _))) => {
                    format!("attest {PAIR_PURPOSE} {nonce} {code}")
                }
                _ => format!("check {code}"),
            };
            std::thread::spawn(move || {
                let v = Verdict::of(taunus_core::authd::request(&line));
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.auth_checked(v));
                });
            });
        }
    }

    pub(super) fn auth_checked(&mut self, v: Verdict) {
        self.applock.checking = false;
        let Some((key, then)) = self.applock.pending.clone() else { return };
        let token = match v {
            Verdict::Right(t) => t,
            Verdict::Wrong | Verdict::Wait(_) => {
                let wait = matches!(v, Verdict::Wait(_));
                if let Verdict::Wait(secs) = v {
                    self.lock.until = Some(Instant::now() + Duration::from_secs(secs));
                }
                let ui = &self.w.auth;
                ui.set_filled(0);
                ui.set_wrong(true);
                let message = if wait { String::new() } else { t!("lock.wrong-passcode") };
                ui.set_message(message.into());
                self.auth_tick();
                return;
            }
            Verdict::Refused(why) => {
                eprintln!("taunus-shell: auth service: {why}");
                self.auth_hide();
                match then {
                    Pending::Attest(a) => {
                        let _ = a.reply.send("refused".into());
                    }
                    Pending::Pair(conn, ..) => {
                        self.companion.send(ToLink::PairFailed { conn, reason: "failed".into() })
                    }
                    Pending::Root(..) => {
                        let info = match why.as_str() {
                            "short" => crate::overlays::RootInfo::Passcode,
                            "nopasscode" => crate::overlays::RootInfo::PasscodeAgain,
                            _ => crate::overlays::RootInfo::Failed,
                        };
                        self.ask(crate::overlays::Ask::RootInfo(info));
                    }
                    _ => {}
                }
                return;
            }
        };
        if let Pending::Attest(a) = &then {
            let _ = a.reply.send(token.unwrap_or_else(|| "refused".into()));
            self.auth_hide();
            self.applock.pending = None;
            eprintln!("taunus-shell: passcode proof for {}", a.purpose);
            return;
        }
        if let Pending::Pair(conn, ..) = &then {
            self.auth_hide();
            match token {
                Some(token) => self.companion.send(ToLink::PairToken { conn: *conn, token }),
                None => {
                    self.companion.send(ToLink::PairFailed { conn: *conn, reason: "failed".into() })
                }
            }
            return;
        }
        if let Pending::Flow(f) = &then {
            self.auth_hide();
            self.flow_confirmed(*f);
            return;
        }
        if let Pending::Root(..) = &then {
            self.auth_hide();
            eprintln!("taunus-shell: rooted debugging on");
            self.root_done();
            return;
        }
        let front = matches!(then, Pending::Front(_));
        if !matches!(
            then,
            Pending::Reset
                | Pending::Attest(_)
                | Pending::Root(..)
                | Pending::Pair(..)
                | Pending::Flow(_)
        ) {
            self.applock.pass = Some(Pass { key: key.clone(), seen: front, at: Instant::now() });
        }
        self.auth_hide();
        eprintln!("taunus-shell: app lock: {key} let in");
        match then {
            Pending::Open(id) => self.open_app_id(&id),
            Pending::Select(k) => self.select_key(&k),
            Pending::Front(_) => {}
            // the auth service has left the marker and restarts the device
            Pending::Reset => self.factory_reset_erasing(),
            Pending::Attest(_) | Pending::Root(..) | Pending::Pair(..) | Pending::Flow(_) => {}
        }
    }

    pub(super) fn auth_back(&mut self) {
        if self.applock.checking {
            return;
        }
        self.applock.code.pop();
        self.w.auth.set_filled(self.applock.code.len() as i32);
    }
}
