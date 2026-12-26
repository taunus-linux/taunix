//! Info banner (+ the hardware keys that feed it), lock screen, dialogs, screen off.
use crate::quickshare::Phase;
use crate::{with, DialogButton, Shell};
use slint::{ComponentHandle, VecModel};
use std::rc::Rc;
use std::time::{Duration, Instant};
use taunus_core::motion::Spring;
use taunus_core::{rootdebug, settings::Settings, tdt};
use taunus_i18n::t;
use taunus_nav::State;
use taunus_wl::Touch;

// ------------------------------------------------------------------ banner

pub struct Hud {
    p: Spring,
    timer: Option<slint::Timer>,
}

impl Hud {
    pub fn new() -> Hud {
        Hud { p: Spring::new(0.0, 0.34, 0.9, 0.002), timer: None }
    }
}

// ------------------------------------------------------------------ lock

#[derive(Default)]
pub struct Lock {
    pub locked: bool,
    /// taunus-authd counts wrong codes; it said when it checks again
    pub until: Option<Instant>,
    code: String,
    checking: bool,
    timer: Option<slint::Timer>,
}

// ------------------------------------------------------------------ dialogs

/// What a dialog asks; the answer goes to `Shell::answered`.
#[derive(Clone, Debug)]
pub enum Ask {
    Developer,
    /// debug builds: rooted debugging after a tap
    DeveloperRoot,
    /// debug builds: it was on before the restart
    RootBoot,
    /// release builds: which allowed computer gets rooted debugging (one at a time, with its fingerprint)
    RootPick {
        keys: Vec<(String, String)>,
        at: usize,
    },
    /// why rooted debugging could not be turned on
    RootInfo(RootInfo),
    TdtAuth {
        key: String,
        peer: String,
    },
    /// a system update is being installed (shown by `cargo xtask deploy`); no buttons, it ends with the restart
    Update {
        wipe: bool,
    },
    /// Settings › About › Factory reset: are you sure? (the passcode comes after)
    FactoryReset,
    /// the reset has been started; no buttons, it ends with the restart
    Erasing,
    /// the assistant wants to restart or turn off the device (power.rs)
    Power {
        restart: bool,
    },
    /// a phone wants to become a companion (companion/): yes, then the passcode
    PairPhone {
        conn: u64,
        name: String,
        nonce: String,
    },
    /// something a phone sends (quickshare/): asked, followed, reported
    Share(zbus::zvariant::OwnedObjectPath),
}

#[derive(Clone, Copy, Debug)]
pub enum RootInfo {
    /// no passcode, or a shorter one than rootdebug::MIN_PASSCODE
    Passcode,
    /// the auth service has no passcode yet (set before it kept its own copy)
    PasscodeAgain,
    NoComputer,
    Failed,
}

#[derive(Default)]
pub struct Dialogs {
    queue: Vec<Ask>,
    pub shares: Vec<crate::quickshare::Share>,
    current: Option<(Ask, Vec<Option<bool>>, u64)>,
    serial: u64,
    /// reads the update's progress while its dialog is up
    progress_timer: Option<slint::Timer>,
}

impl Dialogs {
    /// A restart/power off question is up or waiting: one is enough.
    pub fn has_power(&self) -> bool {
        self.current.iter().map(|c| &c.0).chain(&self.queue).any(|a| matches!(a, Ask::Power { .. }))
    }
}

/// The update's progress, written by taunus-flash while it checks the image: "percent" in /run/taunus-update-progress.
fn update_progress() -> Option<f32> {
    let v: f32 =
        std::fs::read_to_string("/run/taunus-update-progress").ok()?.trim().parse().ok()?;
    Some((v / 100.0).clamp(0.0, 1.0))
}

impl Shell {
    pub fn setup_overlays(&mut self) {
        self.w.lock.on_digit(|d| {
            let d = d.to_string();
            crate::later(move |sh| sh.lock_digit(&d))
        });
        self.w.lock.on_back(|| crate::later(|sh| sh.lock_back()));
        self.w.dialog.on_answer(|i| crate::later(move |sh| sh.dialog_answer(Some(i as usize))));
        if let Some(l) = crate::layer_of(self.w.blackout.window()) {
            l.set_touch_handler(|t| {
                if matches!(t, Touch::Up { .. }) {
                    crate::later(|sh| sh.screen_on());
                }
            });
        }
    }

    // ---- banner
    pub fn hud_show(&mut self, icon: slint::Image, title: &str, sub: &str, level: Option<f32>) {
        let ui = &self.w.hud;
        ui.set_hicon(icon);
        ui.set_htitle(title.into());
        ui.set_sub(sub.into());
        ui.set_level(level.unwrap_or(-1.0));
        if !ui.window().is_visible() {
            let _ = ui.show();
            crate::input(ui.window(), Some(&[]));
            self.raise_privacy_soon();
        }
        self.hud.p.to(1.0, None, None);
        let t = slint::Timer::default();
        t.start(
            slint::TimerMode::SingleShot,
            Duration::from_secs(Settings::load().hud_seconds() as u64),
            || {
                with(|sh| {
                    sh.hud.p.to(0.0, None, None);
                    sh.animate();
                });
            },
        );
        self.hud.timer = Some(t);
        self.animate();
    }

    pub fn hud_step(&mut self, dt: f32) -> bool {
        let p = &mut self.hud.p;
        if p.settled() {
            if p.target == 0.0 && self.w.hud.window().is_visible() {
                let _ = self.w.hud.hide();
            }
            return false;
        }
        p.step(dt);
        self.w.hud.set_p(p.value);
        true
    }

    pub(crate) fn volume_hud(&mut self, v: f32) {
        let ic = self.w.hud.global::<crate::Icon>();
        let icon = if v <= 0.0 {
            ic.get_volume_off()
        } else if v < 0.5 {
            ic.get_volume_down()
        } else {
            ic.get_volume_up()
        };
        self.hud_show(icon, &t!("overlays.volume"), &format!("{}%", (v * 100.0).round()), Some(v));
    }

    pub(crate) fn hw_event(&mut self, ev: HwEvent) {
        if matches!(ev, HwEvent::Power) {
            if self.nav.state == State::Off {
                self.screen_on();
            } else {
                self.screen_off();
            }
            return;
        }
        if let HwEvent::Mute(on) | HwEvent::MuteState(on) = ev {
            self.privacy.muted = on;
            self.privacy_apply();
        }
        if self.nav.state == State::Off || matches!(ev, HwEvent::MuteState(_)) {
            return;
        }
        let ic = self.w.hud.global::<crate::Icon>();
        match ev {
            HwEvent::Volume(v) => {
                self.media_key_volume(v);
                // Settings in front on its Sound page: its slider moves instead of the banner
                let settings_front = self.nav.state == State::App
                    && self.front().is_some_and(|id| {
                        self.tops.get(&id).is_some_and(|t| t.app_id == taunus_core::SETTINGS_APP_ID)
                    });
                if settings_front {
                    std::thread::spawn(move || {
                        if !taunus_core::settings_ipc::send_volume(v) {
                            let _ = slint::invoke_from_event_loop(move || {
                                with(|sh| sh.volume_hud(v));
                            });
                        }
                    });
                } else {
                    self.volume_hud(v);
                }
            }
            HwEvent::Mute(on) => {
                let t =
                    if on { t!("overlays.mic-camera-off") } else { t!("overlays.mic-camera-on") };
                self.hud_show(
                    if on { ic.get_visibility_off() } else { ic.get_mic() },
                    &t,
                    "",
                    None,
                );
            }
            HwEvent::MuteState(_) | HwEvent::Power => {}
            HwEvent::Screenshot => self.screenshot(false),
            HwEvent::Cover(closed) => {
                let t =
                    if closed { t!("overlays.cover-closed") } else { t!("overlays.cover-open") };
                self.hud_show(
                    if closed { ic.get_visibility_off() } else { ic.get_videocam() },
                    &t,
                    "",
                    None,
                );
            }
        }
    }

    /// Save a screenshot to ~/Pictures/Screenshots. `app`: only the app that was in front (Recents covers the screen);
    /// otherwise everything on the screen. Not while the device is locked (the lock screen would be the picture of
    /// whatever is behind it, and a locked device gives nothing away).
    pub fn screenshot(&mut self, app: bool) {
        let ic = self.w.hud.global::<crate::Icon>();
        if self.lock.locked || self.applock.asking() {
            return;
        }
        let ident = if app {
            let id = if self.nav.under == State::App { self.front() } else { None };
            let ident = id
                .filter(|h| !self.applock_hides(&crate::lifecycle::Key::Win(h.clone())))
                .and_then(|h| self.tops.get(&h))
                .and_then(|t| self.proto.as_ref().and_then(|p| p.ident_for(&t.app_id, &t.title)));
            if ident.is_none() {
                self.hud_show(
                    ic.get_screenshot(),
                    &t!("overlays.nothing-capture"),
                    &t!("overlays.open-app-first"),
                    None,
                );
                return;
            }
            ident
        } else {
            None
        };
        let dir = taunus_core::paths::screenshots_dir();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&dir);
            let stem = taunus_core::time::strftime("%Y-%m-%d_%H%M%S");
            let mut path = dir.join(format!("screenshot-{stem}.png"));
            let mut n = 2;
            while path.exists() {
                path = dir.join(format!("screenshot-{stem}-{n}.png"));
                n += 1;
            }
            let mut cmd = std::process::Command::new("grim");
            if let Some(i) = &ident {
                cmd.args(["-T", i]);
            }
            let ok = cmd
                .arg(&path)
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            let name =
                path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| {
                    let ic = sh.w.hud.global::<crate::Icon>();
                    if ok {
                        sh.hud_show(
                            ic.get_screenshot(),
                            &t!("overlays.screenshot-saved"),
                            &name,
                            None,
                        );
                    } else {
                        sh.hud_show(
                            ic.get_screenshot(),
                            &t!("overlays.screenshot-failed"),
                            "",
                            None,
                        );
                    }
                });
            });
        });
    }

    // ---- lock screen
    /// The screen goes off: lock, if Settings › Security says so.
    pub(crate) fn lock_for_screen_off(&mut self) {
        if Settings::load().lock_on_screen_off() {
            self.lock_now();
        }
    }

    pub fn lock_now(&mut self) {
        // unknown (the service is not up yet) locks too; lock_tick lets go once it says there is no passcode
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

    fn unlock(&mut self) {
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

    fn lock_digit(&mut self, d: &str) {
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
        if ui.get_message() == "Wrong passcode" {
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

    fn lock_checked(&mut self, v: crate::applock::Verdict) {
        use crate::applock::Verdict;
        self.lock.checking = false;
        self.pc.forget();
        let msg = match v {
            Verdict::Right(_) => return self.unlock(),
            Verdict::Refused(r) if r == "nopasscode" => return self.unlock(),
            Verdict::Wrong => "Wrong passcode".to_string(),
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

    fn lock_back(&mut self) {
        if self.lock.checking {
            return;
        }
        self.lock.code.pop();
        self.w.lock.set_filled(self.lock.code.len() as i32);
    }

    // ---- dialogs: one at a time, the rest queue
    pub fn ask(&mut self, a: Ask) {
        self.dialogs.queue.push(a);
        if self.dialogs.current.is_none() {
            self.dialog_next();
        }
    }

    fn dialog_next(&mut self) {
        if self.dialogs.queue.is_empty() {
            let _ = self.w.dialog.hide();
            crate::keys::keys_soon();
            return;
        }
        let a = self.dialogs.queue.remove(0);
        let btn = |t: &str, kind: i32| DialogButton { text: t.into(), kind };
        let (title, body, buttons, values, timeout): (
            String,
            String,
            Vec<DialogButton>,
            Vec<Option<bool>>,
            Option<u64>,
        ) = match &a {
            Ask::Developer => (
                t!("dialog.dev-title"),
                t!("dialog.dev-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("dialog.turn-on"), 1)],
                vec![None, Some(true)],
                None,
            ),
            Ask::DeveloperRoot => (
                t!("dialog.root-title"),
                t!("dialog.root-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("dialog.turn-on"), 1)],
                vec![None, Some(true)],
                None,
            ),
            Ask::RootBoot => (
                t!("dialog.root-on-title"),
                t!("dialog.root-on-body"),
                vec![btn(&t!("dialog.disable"), 0), btn(&t!("dialog.keep"), 1)],
                vec![Some(false), Some(true)],
                None,
            ),
            Ask::RootPick { keys, at } => {
                let (key, name) = &keys[*at % keys.len()];
                let name = if name.is_empty() { t!("dialog.computer") } else { name.clone() };
                let mut b = vec![btn(&t!("common.cancel"), 0)];
                let mut v = vec![None];
                if keys.len() > 1 {
                    b.push(btn(&t!("dialog.next-computer"), 0));
                    v.push(Some(false));
                }
                b.push(btn(&t!("dialog.use-computer"), 1));
                v.push(Some(true));
                (
                    t!("dialog.root-title"),
                    t!(
                        "dialog.root-pick-body",
                        rootdebug::LIFETIME / 3600,
                        name,
                        if keys.len() > 1 {
                            t!("dialog.of", at % keys.len() + 1, keys.len())
                        } else {
                            String::new()
                        },
                        rootdebug::fingerprint(key)
                    ),
                    b,
                    v,
                    None,
                )
            }
            Ask::RootInfo(why) => (
                t!("dialog.root-off-title"),
                match why {
                    RootInfo::Passcode => t!("dialog.root-passcode", rootdebug::MIN_PASSCODE),
                    RootInfo::PasscodeAgain => t!("dialog.root-passcode-again"),
                    RootInfo::NoComputer => t!("dialog.root-no-computer"),
                    RootInfo::Failed => t!("dialog.root-failed"),
                },
                vec![btn(&t!("dialog.ok"), 1)],
                vec![None],
                None,
            ),
            Ask::Update { wipe } => (
                t!("dialog.update-title"),
                format!(
                    "{}{}",
                    t!("dialog.update-body"),
                    if *wipe { t!("dialog.update-wipe") } else { String::new() }
                ),
                vec![],
                vec![],
                None,
            ),
            Ask::FactoryReset => (
                t!("dialog.erase-title"),
                t!("dialog.erase-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("dialog.erase-button"), 2)],
                vec![None, Some(true)],
                None,
            ),
            Ask::Erasing => {
                (t!("dialog.erasing-title"), t!("dialog.erasing-body"), vec![], vec![], None)
            }
            // unanswered is no
            Ask::Power { restart } => (
                if *restart { t!("dialog.restart-title") } else { t!("dialog.poweroff-title") },
                t!("dialog.power-body"),
                vec![btn(&t!("dialog.no"), 0), btn(&t!("dialog.yes"), 1)],
                vec![None, Some(true)],
                Some(60),
            ),
            Ask::PairPhone { name, .. } => (
                t!("phone.pair-title", name),
                t!("phone.pair-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("phone.pair"), 1)],
                vec![None, Some(true)],
                Some(110),
            ),
            Ask::TdtAuth { key, peer } => {
                let fp: Vec<&str> = (0..16).step_by(4).map(|i| &key[i..i + 4]).collect();
                (
                    t!("dialog.tdt-title"),
                    t!("dialog.tdt-body", peer, fp.join(":")),
                    vec![btn(&t!("dialog.deny"), 0), btn(&t!("dialog.allow"), 1)],
                    vec![None, Some(true)],
                    Some(60),
                )
            }
            // a card of its own (share.slint), whose buttons these number
            Ask::Share(transfer) => {
                let (buttons, values) = match self.share(transfer).map(|s| &s.phase) {
                    // Decline, another folder, Accept
                    Some(Phase::Asking) => (
                        vec![btn("", 0), btn("", 0), btn("", 1)],
                        vec![None, Some(false), Some(true)],
                    ),
                    // Hide, Cancel
                    Some(Phase::Receiving { .. }) => {
                        (vec![btn("", 0), btn("", 0)], vec![Some(true), Some(false)])
                    }
                    // Close, Open folder
                    Some(Phase::Saved) => (vec![btn("", 0), btn("", 1)], vec![None, Some(true)]),
                    // Close
                    _ => (vec![btn("", 0)], vec![None]),
                };
                (String::new(), String::new(), buttons, values, None)
            }
        };
        self.dialogs.serial += 1;
        let serial = self.dialogs.serial;
        // a phone's held keys do not reach these questions (companion/input.rs)
        if matches!(
            a,
            Ask::DeveloperRoot | Ask::RootBoot | Ask::RootPick { .. } | Ask::TdtAuth { .. }
        ) {
            self.companion_release();
        }
        let ui = &self.w.dialog;
        ui.set_sharing(matches!(a, Ask::Share(_)));
        if let Ask::Share(transfer) = &a {
            let transfer = transfer.clone();
            self.share_redraw(&transfer);
        }
        let ui = &self.w.dialog;
        ui.set_dtitle(title.into());
        ui.set_body(body.into());
        // only the update has a progress bar
        self.dialogs.progress_timer = None;
        ui.set_progress(-1.0);
        if matches!(a, Ask::Update { .. }) {
            ui.set_progress(0.0);
            ui.set_progress_text(t!("dialog.checking-update").into());
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, Duration::from_millis(700), || {
                with(|sh| {
                    let ui = &sh.w.dialog;
                    if let Some(p) = update_progress() {
                        ui.set_progress(p);
                        ui.set_progress_text(
                            t!("dialog.checking-update-percent", (p * 100.0).round() as i32).into(),
                        );
                    }
                });
            });
            self.dialogs.progress_timer = Some(t);
        }
        ui.set_buttons(Rc::new(VecModel::from(buttons)).into());
        self.dialogs.current = Some((a, values, serial));
        let was = ui.window().is_visible();
        let _ = ui.show();
        crate::keys::keys_soon();
        if !was {
            // lock screen (if locked) and system bar stay above
            slint::Timer::single_shot(Duration::from_millis(60), || {
                with(|sh| sh.raise_overlays());
            });
        }
        if let Some(secs) = timeout {
            slint::Timer::single_shot(Duration::from_secs(secs), move || {
                with(|sh| {
                    if sh.dialogs.current.as_ref().is_some_and(|c| c.2 == serial) {
                        sh.dialog_answer(None);
                    }
                });
            });
        }
    }

    pub fn dialog_shows(&self, is: impl Fn(&Ask) -> bool) -> bool {
        self.dialogs.current.as_ref().is_some_and(|c| is(&c.0))
    }

    pub fn dialog_queued(&self, is: impl Fn(&Ask) -> bool) -> bool {
        self.dialogs.queue.iter().any(is)
    }

    /// What the dialog on screen shows has changed.
    pub fn dialog_redraw(&mut self) {
        if let Some((ask, ..)) = self.dialogs.current.take() {
            self.dialogs.queue.insert(0, ask);
            self.dialog_next();
        }
    }

    /// Take back questions that no longer need an answer.
    pub fn drop_dialogs(&mut self, gone: impl Fn(&Ask) -> bool) {
        self.dialogs.queue.retain(|a| !gone(a));
        if self.dialogs.current.as_ref().is_some_and(|c| gone(&c.0)) {
            self.dialogs.current = None;
            self.dialog_next();
        }
    }

    /// The auth service took the factory reset: it left the marker and restarts the device; the user partition is
    /// formatted on the way up (taunus-datamount).
    pub fn factory_reset_erasing(&mut self) {
        eprintln!("taunus-shell: factory reset");
        let _ = self.w.dialog.hide();
        crate::keys::keys_soon();
        self.dialogs.current = None;
        self.dialogs.queue.clear();
        self.ask(Ask::Erasing);
    }

    /// No passcode set: ask the auth service straight away. If it says no the dialog goes away again.
    fn factory_reset_run(&mut self) {
        self.factory_reset_erasing();
        std::thread::spawn(|| {
            let r = taunus_core::attest::service("factory-reset -");
            if r.as_deref() != Ok("ok") {
                eprintln!("taunus-shell: factory reset failed: {r:?}");
                let _ = slint::invoke_from_event_loop(|| {
                    with(|sh| sh.dialog_answer(None));
                });
            }
        });
    }

    pub(crate) fn dialog_answer(&mut self, button: Option<usize>) {
        let Some((ask, values, _)) = self.dialogs.current.take() else { return };
        let v = button.and_then(|i| values.get(i).copied()).flatten();
        match ask {
            Ask::Developer => {
                if v == Some(true) {
                    self.set_developer(true)
                }
            }
            Ask::DeveloperRoot => {
                if v == Some(true) {
                    self.root_on_all()
                }
            }
            Ask::RootBoot => {
                if v == Some(true) {
                    Self::authd("rootdebug keep".into(), |sh, r| match r.as_deref() {
                        Ok("ok") => sh.root_done(),
                        _ => eprintln!("taunus-shell: rooted debugging keep: {r:?}"),
                    });
                } else {
                    Self::root_off();
                }
            }
            Ask::RootPick { keys, at } => match v {
                Some(true) => {
                    let (key, name) = keys[at % keys.len()].clone();
                    self.root_passcode(key, name);
                }
                Some(false) => self.ask(Ask::RootPick { at: (at + 1) % keys.len(), keys }),
                None => {}
            },
            Ask::RootInfo(_) => {}
            Ask::Power { restart } => {
                if v == Some(true) {
                    crate::power::run(if restart { "reboot" } else { "poweroff" }, None);
                }
            }
            Ask::Update { .. } | Ask::Erasing => {}
            // the question first, then the passcode (if there is one): the auth service checks it and erases
            Ask::FactoryReset => {
                if v == Some(true) {
                    if !self.pc.none() {
                        self.factory_reset_passcode();
                    } else {
                        self.factory_reset_run();
                        return;
                    }
                }
            }
            Ask::Share(transfer) => self.share_answered(transfer, v),
            Ask::PairPhone { conn, name, nonce } => {
                self.pair_answered(conn, name, nonce, v == Some(true))
            }
            Ask::TdtAuth { key, peer } => {
                if v == Some(true) {
                    let mut keys: Vec<(String, String)> =
                        tdt::keys().into_iter().filter(|(k, _)| *k != key).collect();
                    keys.push((key.clone(), peer));
                    if let Err(e) = tdt::save_keys(&keys) {
                        eprintln!("taunus-shell: tdt keys: {e}");
                    }
                    // debug builds: rooted debugging that is on includes it
                    self.developer_root_add(&key);
                }
                let _ = tdt::answer(&key, if v == Some(true) { "allow" } else { "deny" });
            }
        }
        // an answer may have asked the next question already
        if self.dialogs.current.is_some() {
            return;
        }
        if self.dialogs.queue.is_empty() {
            let _ = self.w.dialog.hide();
            crate::keys::keys_soon();
        } else {
            self.dialog_next();
        }
    }
}

// ------------------------------------------------------------------ hardware keys

/// What taunus-hwd reported, already turned into what the banner shows.
pub enum HwEvent {
    Volume(f32),
    Mute(bool),
    /// the mute switch's position at start (no banner)
    MuteState(bool),
    Cover(bool),
    /// both volume keys pressed together
    Screenshot,
    /// side/power button pressed
    Power,
}

/// The device's volume buttons, mute switch and camera cover, from taunus-hwd (root reads the keys; the session
/// has no access to /dev/input). On a thread: the volume is changed there too (wpctl takes a moment).
pub fn start_hwkeys() {
    use std::io::BufRead;
    use taunus_system::hwd::{Event, State as HwState, SOCKET};
    let _ = std::thread::Builder::new().name("taunus-hwkeys".into()).spawn(move || {
        let send = |e: HwEvent| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| sh.hw_event(e));
            });
        };
        let mut said = false;
        loop {
            let s = match std::os::unix::net::UnixStream::connect(SOCKET) {
                Ok(s) => s,
                Err(e) => {
                    if !said {
                        eprintln!("taunus-shell: {SOCKET}: {e} (volume/mute/cover banner off until it is there)");
                        said = true;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };
            said = false;
            for line in std::io::BufReader::new(s).lines().map_while(Result::ok) {
                if let Some(st) = HwState::parse(&line) {
                    if let Some(on) = st.mute {
                        send(HwEvent::MuteState(on));
                    }
                    continue;
                }
                match Event::parse(&line) {
                    Some(Event::Volume(up)) => send(HwEvent::Volume(crate::syskeys::volume_step(up))),
                    Some(Event::Mute(on)) => send(HwEvent::Mute(on)),
                    Some(Event::Cover(c)) => send(HwEvent::Cover(c)),
                    Some(Event::Screenshot) => send(HwEvent::Screenshot),
                    Some(Event::Power) => send(HwEvent::Power),
                    None => {}
                }
            }
            // taunus-hwd restarted: connect again
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}
