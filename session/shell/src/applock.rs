//! App lock: apps chosen in Settings › Security ask for the passcode every time they come to the front, however
//! they get there (home grid, Recents, the sideways flick, another app opening them). A shell service, not part of
//! any app: it watches windows, so every app can be locked (the list is taunus_core::settings::APP_LOCK_APPS).
//!
//! Opening from the shell asks first and opens after; a locked app that turns up in front some other way is
//! covered at once and stays covered until the passcode is right (Cancel goes home). Once let in, the app stays
//! open until it leaves the front or the screen turns off. Wrong codes count with the lock screen's.
use crate::lifecycle::Key;
use crate::{with, Shell};
use slint::ComponentHandle;
use std::time::{Duration, Instant};
use taunus_companion_ipc::{ToLink, PAIR_PURPOSE};
use taunus_companion_proto::api::Flow;
use taunus_core::settings::{Settings, APP_LOCK_APPS};
use taunus_i18n::t;
use wayland_client::backend::ObjectId;

/// What to do once the passcode is right.
#[derive(Clone)]
pub enum Pending {
    Open(String),
    Select(Key),
    Front(ObjectId),
    /// factory reset (Settings › About): after the question, the passcode; taunus-authd checks it and erases
    Reset,
    /// a program asks for a signed proof of the passcode (taunus_core::attest)
    Attest(Attest),
    /// release builds: rooted debugging for this computer (key, name); taunus-authd checks the code
    Root(String, String),
    /// a phone becomes a companion (companion/): the proof for linkd (connection, nonce, the phone's name)
    Pair(u64, String, String),
    /// a change a phone asked for that loosens a lock (companion/flows.rs)
    Flow(Flow),
}

/// What the check of an entered code came to.
pub(crate) enum Verdict {
    /// right (with the proof, for a program's request)
    Right(Option<String>),
    Wrong,
    /// too many wrong codes: the auth service checks again in this many seconds
    Wait(u64),
    /// the auth service said no for another reason (its answer)
    Refused(String),
}

impl Verdict {
    /// An answer of taunus-authd (taunus_core::attest::service).
    pub(crate) fn of(r: Result<String, String>) -> Verdict {
        let r = r.unwrap_or_else(|e| e);
        if r == "ok" || r.starts_with(taunus_core::attest::VERSION) {
            return Verdict::Right(r.starts_with(taunus_core::attest::VERSION).then_some(r));
        }
        match r.split_once(' ') {
            _ if r == "wrong" => Verdict::Wrong,
            Some(("wait", n)) => Verdict::Wait(n.trim().parse().unwrap_or(30)),
            _ => Verdict::Refused(r),
        }
    }
}

/// A program's request for a proof, and where its answer goes.
#[derive(Clone)]
pub struct Attest {
    pub purpose: String,
    pub nonce: String,
    /// the program's name, for the passcode screen
    pub who: String,
    pub reply: std::sync::mpsc::Sender<String>,
}

struct Pass {
    key: String,
    /// it has been in front since
    seen: bool,
    at: Instant,
}

#[derive(Default)]
pub struct AppLock {
    /// locked keys (empty without a passcode), read from disk at most once a second (thumbnails ask per frame)
    cache: std::cell::RefCell<Option<(Instant, Vec<String>)>>,
    pending: Option<(String, Pending)>,
    pass: Option<Pass>,
    code: String,
    checking: bool,
    timer: Option<slint::Timer>,
}

impl AppLock {
    pub fn asking(&self) -> bool {
        self.pending.is_some()
    }

    /// What the passcode on screen is for.
    pub fn pending(&self) -> Option<&Pending> {
        self.pending.as_ref().map(|p| &p.1)
    }

    /// The passcode for rooted debugging is being asked.
    pub fn asks_root(&self) -> bool {
        matches!(self.pending, Some((_, Pending::Root(..))))
    }
}

impl Shell {
    pub fn setup_applock(&mut self) {
        let ui = &self.w.auth;
        ui.on_digit(|d| {
            let d = d.to_string();
            crate::later(move |sh| sh.auth_digit(&d))
        });
        ui.on_back(|| crate::later(|sh| sh.auth_back()));
        ui.on_cancel(|| crate::later(|sh| sh.auth_cancel()));
    }

    /// A program asked for a proof that the user knows the passcode.
    pub fn attest_begin(&mut self, a: Attest) {
        if self.applock.asking() || self.pc.none() {
            let _ = a.reply.send(if self.pc.none() { "no passcode is set" } else { "busy" }.into());
            return;
        }
        let key = format!("attest:{}", a.purpose);
        self.auth_show(key, Pending::Attest(a));
    }

    /// Release builds, rooted debugging: the passcode for the chosen computer (its fingerprint on the screen).
    pub fn root_passcode(&mut self, key: String, name: String) {
        if self.applock.asking() {
            return;
        }
        self.auth_show("rootdebug".into(), Pending::Root(key, name));
    }

    /// The passcode that pairs a phone. False: another passcode question is up.
    pub fn pair_passcode(&mut self, conn: u64, name: String, nonce: String) -> bool {
        if self.applock.asking() {
            return false;
        }
        self.auth_show("pair-phone".into(), Pending::Pair(conn, nonce, name));
        true
    }

    /// The passcode for a change a phone asked for. False: another passcode question is up.
    pub fn flow_passcode(&mut self, flow: Flow) -> bool {
        if self.applock.asking() {
            return false;
        }
        self.auth_show("flow".into(), Pending::Flow(flow));
        true
    }

    /// linkd no longer waits for the passcode of a pairing.
    pub fn applock_drop_pair(&mut self) {
        if matches!(self.applock.pending, Some((_, Pending::Pair(..)))) {
            self.auth_hide();
        }
    }

    /// A guest connected: apps let in before ask again.
    pub fn applock_forget(&mut self) {
        self.applock.pass = None;
    }

    /// Settings › About › Factory reset: the question, then the passcode (if there is one; overlays.rs).
    pub fn factory_reset_begin(&mut self) {
        if self.applock.asking() {
            return;
        }
        self.ask(crate::overlays::Ask::FactoryReset);
    }

    /// The user said yes: the passcode, checked by the auth service, which then erases and restarts.
    pub fn factory_reset_passcode(&mut self) {
        if !self.applock.asking() {
            self.auth_show("factory-reset".into(), Pending::Reset);
        }
    }

    /// The lock key of an app (a window's app id or a desktop id), if it is locked now.
    pub fn locked_key(&self, app_id: &str) -> Option<String> {
        if app_id.is_empty() {
            return None;
        }
        if self.guest_locks(app_id) {
            return Some(app_id.to_string());
        }
        let mut c = self.applock.cache.borrow_mut();
        if c.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(1)) {
            let on = if self.pc.none() { Vec::new() } else { Settings::load().app_lock() };
            *c = Some((Instant::now(), on));
        }
        let on = &c.as_ref().unwrap().1;
        APP_LOCK_APPS.iter().map(|(k, _)| *k).filter(|k| on.iter().any(|o| o == k)).find_map(|k| {
            let desktop = format!("{k}.desktop");
            let hit = app_id == k
                || app_id == desktop
                || self.apps.iter().any(|a| a.id == desktop && a.matches(app_id))
                || app_id.eq_ignore_ascii_case(k);
            hit.then(|| k.to_string())
        })
    }

    fn let_in(&self, key: &str) -> bool {
        self.applock.pass.as_ref().is_some_and(|p| p.key == key)
    }

    /// Before the shell opens or raises an app: false = held back until the passcode is right.
    pub fn applock_allows(&mut self, app_id: &str, then: Pending) -> bool {
        let Some(key) = self.locked_key(app_id) else { return true };
        if self.let_in(&key) {
            return true;
        }
        self.auth_show(key, then);
        false
    }

    /// The window list or the front changed: let-ins expire, a locked app in front unasked gets covered.
    pub fn applock_check(&mut self) {
        // Recents and the swipe show cards, not the app: nothing to decide there
        if matches!(self.nav.state, taunus_nav::State::Recents | taunus_nav::State::Drag) {
            return;
        }
        let front = self.front();
        let front_key = front
            .as_ref()
            .and_then(|id| self.tops.get(id))
            .and_then(|t| self.locked_key(&t.app_id));
        if let Some(p) = &mut self.applock.pass {
            if front_key.as_deref() == Some(p.key.as_str()) {
                p.seen = true;
            } else if p.seen || p.at.elapsed() > Duration::from_secs(20) {
                self.applock.pass = None;
            }
        }
        if let (Some(key), Some(id)) = (front_key, front) {
            if !self.let_in(&key) && !self.applock.asking() {
                eprintln!("taunus-shell: app lock: {key} came to the front");
                self.auth_show(key, Pending::Front(id));
            }
        }
    }

    /// Screen off: every let-in ends; a question that was open is dropped.
    pub fn applock_reset(&mut self) {
        self.applock.pass = None;
        if self.applock.asking() {
            self.auth_cancel();
        }
    }

    /// Recents thumbnails of locked apps are not shown (their icon is).
    pub fn applock_hides(&self, k: &Key) -> bool {
        let app_id = match k {
            Key::Win(id) => self.tops.get(id).map(|t| t.app_id.clone()),
            Key::Ghost(g) => self.ghosts.iter().find(|x| x.key == *g).map(|x| x.app_id.clone()),
        };
        app_id.is_some_and(|a| self.locked_key(&a).is_some())
    }

    fn auth_show(&mut self, key: String, then: Pending) {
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

    fn auth_tick(&mut self) {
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

    fn auth_digit(&mut self, d: &str) {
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
        if ui.get_message() == "Wrong passcode" {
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

    fn auth_checked(&mut self, v: Verdict) {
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
                ui.set_message(if wait { "" } else { "Wrong passcode" }.into());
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

    fn auth_back(&mut self) {
        if self.applock.checking {
            return;
        }
        self.applock.code.pop();
        self.w.auth.set_filled(self.applock.code.len() as i32);
    }
}
