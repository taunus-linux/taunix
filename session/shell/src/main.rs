//! taunus-shell: the device's touch shell on labwc. One process, one layer surface per job:
//!
//!   home        background layer: wallpaper (sharp; blurred behind apps), clock, app grid, settings button
//!   pill        bottom edge, over apps: swipe up = Home, swipe up and hold = Recents, flick sideways =
//!               previous app
//!   stage       what moves during the swipe-up: the app shrinking into its card, the Recents carousel
//!   keyboard    on-screen keyboard (floating or docked), types through virtual-keyboard, shows itself
//!               when an app's text field takes focus (input-method)
//!   hud         info banner from the top (volume, mute switch, camera cover)
//!   privacy     system bar on a screen edge: microphone / camera / location in use, developer mode
//!   lock        passcode lock (boot, screen off)
//!   dialog      questions over everything (developer mode, USB debugging, rooted debugging)
//!   blackout    screen off
//!   aod         always-on display (screen off with a clock, if enabled)
//!   auth        app lock: the passcode before a locked app shows
//!
//! Control a running shell (as the session user), same commands as the socket:
//!   taunus-shell --home | --recents | --settings [page] | --textsize <0-4> | --kbd show|hide|toggle
//!                --open <desktop id> | --state | --lock | --screenoff | --sync 0-100|done|off | --hud test|volume|long | --media test|off
//!                --privacy toggle|sim mic,camera,location|off | --bar on|off|left|right | --fps on|off
//!                --wallpaper new | --developer ask|off|root ask|root off | --kstate
//!                --ktouch down|move|up <id> <x> <y> | --sim home|hold|cancel [seconds held]
//!                --key home|volume-up|volume-down|mute|power (labwc's keybinds) | --back | --vkey <evdev code>
//!
//! Navigation is the state machine in taunus-nav: every action asks it first and is dropped if the
//! current state does not allow it.
taunus_i18n::load!();
#[macro_use]
mod windows;
mod aod;
mod applock;
mod boot;
mod commands;
mod companion;
mod developer;
mod keys;
mod launch;
mod lifecycle;
mod media;
mod osk;
mod overlays;
mod passcode_state;
mod power;
mod privacy;
mod proto;
mod quickshare;
mod remotes;
mod rotate;
mod stage;
mod syncscreen;
mod syskeys;
mod voice;

use slint::{ComponentHandle, Model, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use taunus_core::{apps, control, hw, rootdebug, settings::Settings, tdt};
use taunus_i18n::t;
use taunus_nav::{Event as Ev, Nav, State};
use taunus_theme::Look;
use taunus_wallpaper as wp;
pub use taunus_wl::{Anchor, KeyboardInteractivity, LayerKind, LayerSpec};
use wayland_client::{backend::ObjectId, Proxy};

slint::include_modules!();
use commands::{client, listen, listen_auth, CLI};
pub use windows::*;

pub const PILL_ZONE: (u32, u32) = (520, 44);
pub const PILL_HEIGHT: f32 = 28.0;
pub const HOLD_SPEED: f32 = 0.12;
pub const HOLD_TIME: f32 = 0.16;
pub const HOLD_MIN_PX: f32 = 50.0;
pub const HOME_PROJECTED: f32 = 220.0;
const ICON_THEMES: &[&str] = &["Adwaita"];
pub const GTK_ENV: &[(&str, &str)] = &[("GTK_CSD", "0")];

// ------------------------------------------------------------------ shell state

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
    static T0: Instant = Instant::now();
}

/// Run `f` on the shell now. Must not be called while the shell is borrowed (use [`later`]).
pub fn with<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    SHELL.with(|s| match s.try_borrow_mut() {
        Ok(mut s) => s.as_mut().map(f),
        Err(_) => {
            eprintln!("taunus-shell: re-entered shell state (bug)");
            None
        }
    })
}

/// Run `f` on the shell from the event loop (safe from Slint callbacks and timers).
pub fn later(f: impl FnOnce(&mut Shell) + 'static) {
    slint::Timer::single_shot(Duration::ZERO, move || {
        with(f);
    });
}

pub fn now_ms() -> f64 {
    T0.with(|t| t.elapsed().as_secs_f64() * 1000.0)
}

pub fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

pub struct Top {
    pub handle: proto::Handle,
    pub title: String,
    pub app_id: String,
    pub states: Vec<u32>,
    pub order: u64,
}

impl Top {
    pub fn minimized(&self) -> bool {
        self.states.contains(&proto::MINIMIZED)
    }
}

pub struct Shell {
    pub nav: Nav,
    pub w: Wins,
    pub proto: Option<Arc<proto::Proto>>,
    pub size: (f32, f32),
    pub tops: HashMap<ObjectId, Top>,
    counter: u64,
    pub apps: Vec<apps::App>,
    icons: HashMap<String, Option<slint::Image>>,
    pub thumbs: HashMap<ObjectId, slint::Image>,
    thumb_time: HashMap<ObjectId, Instant>,
    thumb_busy: std::collections::HashSet<ObjectId>,
    thumb_front: Option<(ObjectId, Instant)>,
    pub stage: stage::Stage,
    pub pill: stage::Pill,
    pub kbd: osk::Kbd,
    pub hud: overlays::Hud,
    pub lock: overlays::Lock,
    pub dialogs: overlays::Dialogs,
    pub privacy: privacy::Privacy,
    pub surface_color: slint::Color,
    quiet_until: Instant,
    reconcile: Option<slint::Timer>,
    anim: slint::Timer,
    last_frame: Option<Instant>,
    backlight: hw::Backlight,
    saved_light: Option<f32>,
    /// no gestures (Setup runs or Home button in system bar is active)
    pill_off: bool,
    /// global transition animations (Settings > Display)
    animations: bool,
    tdtd: Option<std::process::Child>,
    _timers: Vec<slint::Timer>,
    // ---- app lifecycle (lifecycle.rs)
    /// apps ended in the background, still shown in Recents
    pub ghosts: Vec<lifecycle::Ghost>,
    ghost_seq: u64,
    /// out of sight since
    bg_since: HashMap<ObjectId, Instant>,
    /// windows whose app is being ended
    pub ending: std::collections::HashSet<ObjectId>,
    /// pid of each app we started (lowercase desktop id / app id)
    launched: HashMap<String, u32>,
    lifecycle_timers: Vec<slint::Timer>,
    // ---- voice assistant panel (voice.rs)
    pub voice: voice::Panel,
    // ---- Now Playing, a phone over Bluetooth (media.rs)
    pub media: media::Media,
    // ---- a companion phone (companion/)
    pub companion: companion::Companion,
    // ---- always-on display (aod.rs), app lock (applock.rs)
    pub aod: aod::Aod,
    pub launch: launch::Launch,
    pub applock: applock::AppLock,
    /// the passcode as taunus-authd last told
    pub pc: passcode_state::Known,
    pub boot: boot::Boot,
    /// the surface with the keyboard (keys.rs)
    pub keys_owner: keys::Owner,
    /// last Home key press (a second one soon after opens Recents)
    last_home: Option<Instant>,
    /// the app that opened the one in front through `open`/`settings` (Back returns there)
    opener: Option<String>,
}

// ------------------------------------------------------------------ clock

pub use taunus_core::time::strftime;

/// Clock on home and lock screen: now and at the start of every minute.
fn clock_tick() {
    with(|sh| {
        let (t, d) = (strftime("%H:%M"), strftime("%A, %-d %B"));
        sh.w.home.set_time(t.clone().into());
        sh.w.home.set_date(d.clone().into());
        sh.w.ring.set_time(t.clone().into());
        sh.w.aod.set_time(t.clone().into());
        sh.w.aod.set_date(d.clone().into());
        sh.aod_minute();
        sh.aod_schedule();
        follow_backgrounds();
        sh.w.lock.set_time(t.into());
        sh.w.lock.set_date(d.into());
    });
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let wait = Duration::from_millis(60_000 - (now.as_millis() % 60_000) as u64 + 50);
    slint::Timer::single_shot(wait, clock_tick);
}

// ------------------------------------------------------------------ helpers

/// Start a program detached with extra environment, reaped by a thread.
pub fn spawn_env(argv: &[&str], env: &[(&str, &str)]) -> std::io::Result<u32> {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new(argv[0]);
    c.args(&argv[1..]).stdin(std::process::Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = c.spawn()?;
    let pid = child.id();
    std::thread::spawn(move || child.wait());
    Ok(pid)
}

/// Parse a binary PPM (what grim writes with `-t ppm`).
pub fn parse_ppm(data: &[u8]) -> Option<(usize, usize, &[u8])> {
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 && i < data.len() {
        while i < data.len() && data[i].is_ascii_whitespace() {
            i += 1;
        }
        if data.get(i) == Some(&b'#') {
            while i < data.len() && data[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let s = i;
        while i < data.len() && !data[i].is_ascii_whitespace() {
            i += 1;
        }
        fields.push(std::str::from_utf8(&data[s..i]).ok()?);
    }
    if fields.len() < 4 || fields[0] != "P6" || fields[3] != "255" {
        return None;
    }
    let (w, h): (usize, usize) = (fields[1].parse().ok()?, fields[2].parse().ok()?);
    let px = data.get(i + 1..i + 1 + w * h * 3)?;
    Some((w, h, px))
}

fn grim(args: &[&str]) -> Option<Vec<u8>> {
    let out = std::process::Command::new("grim")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

// ------------------------------------------------------------------ the shell

impl Shell {
    // ---- navigation
    /// Ask the state machine; false = not allowed now (do nothing).
    pub fn fire(&mut self, e: Ev) -> bool {
        match self.nav.fire(e) {
            Some(f) => {
                if f.changed {
                    eprintln!(
                        "taunus-shell: {} {} -> {} (under {})",
                        e.name(),
                        f.from.name(),
                        f.to.name(),
                        self.nav.under.name()
                    );
                    self.sync_wallpaper();
                    self.keys_update();
                }
                true
            }
            None => false,
        }
    }

    fn sync_wallpaper(&mut self) {
        let in_app = self.nav.state == State::App;
        if in_app != self.w.home.get_in_app() {
            self.w.home.set_in_app(in_app);
            input(self.w.home.window(), if in_app { Some(&[]) } else { None });
        }
        if self.nav.state == State::Home {
            load_apps();
            self.w.home.set_setup_ending(false);
        }
        self.refresh_backdrop();
    }

    // ---- windows of apps
    /// Open windows, most recently used first (shell surfaces left out).
    pub fn ordered(&self) -> Vec<ObjectId> {
        let mut v: Vec<&Top> = self
            .tops
            .values()
            .filter(|t| !taunus_core::IGNORED_APP_IDS.contains(&t.app_id.as_str()))
            .collect();
        v.sort_by(|a, b| b.order.cmp(&a.order));
        v.into_iter().map(|t| t.handle.id()).collect()
    }

    /// The app on screen right now (None on the home screen).
    pub fn front(&self) -> Option<ObjectId> {
        let first = self.ordered().into_iter().next()?;
        (!self.tops[&first].minimized()).then_some(first)
    }

    pub fn activate(&self, id: &ObjectId) {
        if let (Some(p), Some(t)) = (&self.proto, self.tops.get(id)) {
            p.activate(&t.handle);
        }
    }

    pub fn close_window(&self, id: &ObjectId) {
        if let (Some(p), Some(t)) = (&self.proto, self.tops.get(id)) {
            p.close(&t.handle);
        }
    }

    fn minimize_all(&self) {
        if let Some(p) = &self.proto {
            for id in self.ordered() {
                p.minimize(&self.tops[&id].handle);
            }
            p.flush();
        }
    }

    fn on_proto(&mut self, ev: proto::Event) {
        match ev {
            proto::Event::Window { handle, title, app_id, states } => {
                let id = handle.id();
                let activated = states.contains(&proto::ACTIVATED);
                let was = self.tops.get(&id).map(|t| t.states.contains(&proto::ACTIVATED));
                if activated && was != Some(true) {
                    self.counter += 1;
                }
                let order = if activated && was != Some(true) {
                    self.counter
                } else {
                    self.tops.get(&id).map(|t| t.order).unwrap_or_else(|| {
                        self.counter += 1;
                        self.counter
                    })
                };
                let new = !self.tops.contains_key(&id);
                if new {
                    self.forget_ghost_of(&app_id);
                }
                let minimized = states.contains(&proto::MINIMIZED);
                self.tops.insert(id, Top { handle, title, app_id, states, order });
                self.toplevels_changed();
                // a locked app coming to the front is covered at once, not after the window list settled
                if activated && !minimized {
                    self.applock_check();
                }
            }
            proto::Event::Closed(h) => {
                let id = h.id();
                self.tops.remove(&id);
                self.thumbs.remove(&id);
                self.ending.remove(&id);
                self.bg_since.remove(&id);
                self.toplevels_changed();
            }
            proto::Event::TextInput(on) => {
                self.companion_text_input(on);
                self.kbd_follow_text_input(on);
            }
            proto::Event::Field(f) => self.companion_field(f),
            proto::Event::GrabKey { code, pressed } => self.osk_grab_key(code, pressed),
        }
    }

    /// The window list changed: Recents follows now, HOME/APP once the list settled.
    fn toplevels_changed(&mut self) {
        self.stage_sync();
        self.reconcile = Some(slint::Timer::default());
        if let Some(t) = &self.reconcile {
            t.start(slint::TimerMode::SingleShot, Duration::from_millis(120), || {
                with(|sh| sh.reconcile());
            });
        }
    }

    fn reconcile(&mut self) {
        if Instant::now() < self.quiet_until {
            let t = slint::Timer::default();
            t.start(slint::TimerMode::SingleShot, Duration::from_millis(150), || {
                with(|sh| sh.reconcile());
            });
            self.reconcile = Some(t);
            return;
        }
        let shown = self.front().is_some();
        self.fire(if shown { Ev::AppShown } else { Ev::AppGone });
        self.update_chrome();
        self.applock_check();
        self.companion_front(false);
    }

    /// The pill stays up everywhere except in Setup or when the Home button in the system bar replaces it.
    pub fn update_chrome(&mut self) {
        let off = self.in_setup() || self.privacy.home_btn;
        if off != self.pill_off {
            self.pill_off = off;
            self.w.pill.set_off(off);
            self.apply_pill_input();
        }
        self.refresh_backdrop();
    }

    /// Setup is running: it has to be finished (or left through its own buttons), no way home.
    pub fn in_setup(&self) -> bool {
        self.tops.values().any(|t| t.app_id == taunus_core::SETUP_APP_ID)
    }

    pub fn apply_pill_input(&self) {
        if self.pill_off {
            input(self.w.pill.window(), Some(&[]));
        } else {
            input(self.w.pill.window(), None);
        }
    }

    // ---- apps
    pub fn app_for(&self, app_id: &str) -> Option<&apps::App> {
        self.apps.iter().find(|a| a.matches(app_id))
    }

    /// Icon of a window's app (cached), and its display name.
    pub fn app_look(&mut self, app_id: &str) -> (slint::Image, String) {
        let ic = self.w.stage.global::<Icon>();
        if app_id == taunus_core::SETTINGS_APP_ID {
            return (ic.get_settings(), t!("shell.settings"));
        }
        if app_id == taunus_core::SETUP_APP_ID {
            return (ic.get_tune(), t!("shell.setup"));
        }
        let app = self.app_for(app_id).cloned();
        let name = app.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| {
            if app_id.is_empty() {
                t!("shell.app")
            } else {
                app_id.into()
            }
        });
        let img = app.and_then(|a| {
            let icon = a.icon.clone()?;
            self.icons
                .entry(icon.clone())
                .or_insert_with(|| {
                    apps::icon_path(&icon, 128, ICON_THEMES)
                        .and_then(|p| slint::Image::load_from_path(&p).ok())
                })
                .clone()
        });
        (img.unwrap_or_else(|| ic.get_apps()), name)
    }

    fn open_app_id(&mut self, id: &str) {
        self.open_app_from(id, None);
    }

    /// Open an app; `from` = where its icon is on the home screen (x, y, has an icon of its own): it opens out of it.
    fn open_app_from(&mut self, id: &str, from: Option<(f32, f32, bool)>) {
        let Some(app) =
            self.apps.iter().find(|a| a.id == id || a.id == format!("{id}.desktop")).cloned()
        else {
            eprintln!("taunus-shell: open {id}: no such app");
            return;
        };
        if !matches!(self.nav.state, State::Home | State::App) {
            return;
        }
        if !self.applock_allows(&app.id, applock::Pending::Open(id.to_string())) {
            return;
        }
        if let Some((x, y, has_icon)) = from {
            if self.nav.state == State::Home {
                self.launch_begin(&app, x, y, has_icon);
            }
        }
        let running = self.ordered().into_iter().find(|h| app.matches(&self.tops[h].app_id));
        if let Some(h) = running {
            self.activate(&h);
            return;
        }
        // ended in the background (still in Recents): it comes back as it was
        let restore = self.ghosts.iter().any(|g| app.matches(&g.app_id));
        self.start_app(&app.id, restore);
    }

    /// The gear on the home screen: Settings opens out of it.
    fn open_settings_from(&mut self, from: Option<(f32, f32)>) {
        if let Some((x, y)) = from {
            if self.nav.state == State::Home {
                // the gear is a 56 px button with a 28 px symbol
                self.launch_begin_sized(&apps::settings_app(), x, y, false, 56.0, 28.0);
            }
        }
        self.open_settings("");
    }

    /// Settings is an app of its own (taunus-settings, no desktop entry): raise it or start it.
    fn open_settings(&mut self, page: &str) {
        let h = self
            .ordered()
            .into_iter()
            .find(|h| self.tops[h].app_id == taunus_core::SETTINGS_APP_ID);
        if let Some(h) = &h {
            self.activate(h);
        }
        if h.is_none() || !page.is_empty() {
            let sock = self.proto.as_ref().and_then(|p| p.sandbox.clone());
            let mut env: Vec<(&str, &str)> = Vec::new();
            if let Some(s) = &sock {
                env.push(("WAYLAND_DISPLAY", s));
            }
            let mut argv = vec!["/usr/local/bin/taunus-settings"];
            if !page.is_empty() {
                argv.push(page);
            }
            if let Err(e) = spawn_env(&argv, &env) {
                eprintln!("taunus-shell: settings: {e}");
            }
        }
    }

    pub fn go_home(&mut self, via_gesture: bool) {
        self.opener = None;
        if !via_gesture {
            self.snapshot_front();
            if !self.fire(Ev::GoHome) {
                return;
            }
        }
        self.quiet_until = Instant::now() + Duration::from_millis(500);
        self.update_chrome();
        if !via_gesture {
            self.stage_dismiss();
        }
        self.kbd_hide();
        self.minimize_all();
    }

    /// Flick along the pill: jump to the previous app.
    pub fn quick_switch(&mut self) {
        self.opener = None;
        let order = self.ordered();
        self.snapshot_front();
        if !self.fire(Ev::QuickSwitch) {
            return;
        }
        let target =
            if self.front().is_some() && order.len() > 1 { order.get(1) } else { order.first() };
        if let Some(t) = target.cloned() {
            self.activate(&t);
        }
    }

    pub fn show_recents(&mut self) {
        if self.nav.state == State::Recents {
            if self.fire(Ev::Close) {
                self.stage_close(None);
            }
            return;
        }
        self.snapshot_front();
        if !self.fire(Ev::ShowRecents) {
            return;
        }
        self.kbd_hide();
        self.stage_open_recents();
    }

    pub fn clear_recents(&mut self) {
        for h in self.ordered() {
            self.close_window(&h);
        }
        self.ghosts.clear();
        self.recents_emptied();
    }

    pub fn recents_emptied(&mut self) {
        if self.fire(Ev::Cleared) {
            self.stage_close(None);
        }
    }

    // ---- thumbnails for Recents: `grim -T <window>` captures one window without any overlay, at the screen's
    // full resolution (the launch animation grows it to the whole screen: half of it looked blurred)
    pub fn snapshot_front(&mut self) {
        if self.nav.under == State::App {
            if let Some(h) = self.front() {
                self.capture(h);
            }
        }
    }

    fn capture(&mut self, h: ObjectId) {
        let Some(t) = self.tops.get(&h) else { return };
        let Some(ident) = self.proto.as_ref().and_then(|p| p.ident_for(&t.app_id, &t.title)) else {
            return;
        };
        if !self.thumb_busy.insert(h.clone()) {
            return;
        }
        self.thumb_time.insert(h.clone(), Instant::now());
        std::thread::spawn(move || {
            let px = grim(&["-T", &ident, "-t", "ppm", "-"]).and_then(|d| {
                let (w, hh, px) = parse_ppm(&d)?;
                Some(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(
                    px, w as u32, hh as u32,
                ))
            });
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| {
                    sh.thumb_busy.remove(&h);
                    if let Some(px) = px {
                        if sh.tops.contains_key(&h) {
                            sh.thumbs.insert(h, slint::Image::from_rgb8(px));
                            sh.stage_render();
                        }
                    }
                });
            });
        });
    }

    /// Once a second: keep the front app's thumbnail fresh.
    fn refresh_thumbs(&mut self) {
        if self.nav.state != State::App {
            return;
        }
        let Some(h) = self.front() else { return };
        let now = Instant::now();
        if self.thumb_front.as_ref().map(|(f, _)| f) != Some(&h) {
            self.thumb_front = Some((h.clone(), now));
        }
        let since = self.thumb_front.as_ref().map(|(_, t)| now - *t).unwrap_or_default();
        let age = self.thumb_time.get(&h).map(|t| now - *t).unwrap_or(Duration::MAX);
        let every = if self.thumbs.contains_key(&h) { 25 } else { 4 };
        if since > Duration::from_millis(1500) && age > Duration::from_secs(every) {
            self.capture(h);
        }
    }

    // ---- look
    fn apply_text_step(&mut self, step: usize) {
        let Some(&(_, scale)) = taunus_core::settings::TEXT_STEPS.get(step) else { return };
        if let Err(e) = taunus_core::settings::write_text_files(step) {
            eprintln!("taunus-shell: text size files: {e}");
        }
        each_theme!(self.w, |t| taunus_theme::apply_text_scale!(t, scale));
    }

    /// The font chosen in settings.json (Settings > Display), here and in the GTK/foot files.
    fn apply_font(&mut self) {
        let s = Settings::load();
        let font = s.font();
        let _ = taunus_core::settings::write_text_files(s.text_step());
        each_theme!(self.w, |t| taunus_theme::apply_font!(t, font));
    }

    fn apply_animations(&mut self, on: bool) {
        self.animations = on;
        each_theme!(self.w, |t| taunus_theme::apply_animations!(t, on));
    }

    /// Colours blend to the look's scheme; its wallpaper (if it has one) cross-fades in.
    fn set_look(&mut self, look: &Look) {
        self.boot.look.get_or_insert_with(Instant::now);
        let scale = look.text_scale;
        let anims = look.animations;
        let font = look.font;
        self.animations = anims;
        each_theme!(self.w, |t| {
            taunus_theme::apply_text_scale!(t, scale);
            taunus_theme::apply_animations!(t, anims);
            taunus_theme::apply_font!(t, font);
        });
        taunus_theme::fade::fade_scheme(look.scheme.clone(), |s| {
            let s = s.clone();
            with(move |sh| {
                sh.surface_color = Look::color(s.surface);
                each_theme!(sh.w, |t| taunus_theme::apply_colours!(t, &s));
                sh.privacy_render();
            });
        });
        let Some((sharp, blur)) = look.images() else { return };
        // nothing shown yet (startup): no fade
        let had = self.w.home.global::<Theme>().get_wallpaper().size().width > 0;
        each_theme!(self.w, |t| {
            if had {
                t.set_wallpaper_old(t.get_wallpaper());
                t.set_wallpaper_blur_old(t.get_wallpaper_blur());
                t.set_wallpaper_fade(0.0);
            }
            t.set_wallpaper(sharp.clone());
            t.set_wallpaper_blur(blur.clone());
        });
        if had {
            taunus_theme::fade::tween("wallpaper", taunus_theme::fade::WALLPAPER, |p| {
                with(|sh| {
                    each_theme!(sh.w, |t| {
                        t.set_wallpaper_fade(p);
                        if p >= 1.0 {
                            // the previous images are not needed any more
                            t.set_wallpaper_old(Default::default());
                            t.set_wallpaper_blur_old(Default::default());
                        }
                    });
                });
            });
        }
    }

    // ---- frame loop: one timer steps every spring while anything moves
    pub fn animate(&mut self) {
        if !self.anim.running() {
            self.last_frame = Some(Instant::now());
            self.anim.start(slint::TimerMode::Repeated, Duration::from_millis(16), || {
                with(|sh| sh.frame());
            });
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = if self.animations {
            self.last_frame.map(|t| (now - t).as_secs_f32()).unwrap_or(0.016).clamp(0.001, 0.05)
        } else {
            2.0
        };
        self.last_frame = Some(now);
        let mut busy = false;
        busy |= self.stage_step(dt);
        busy |= self.pill_step(dt);
        busy |= self.media_step(dt);
        busy |= self.kbd_step(dt);
        busy |= self.hud_step(dt);
        busy |= self.privacy_step(dt);
        busy |= self.aod_step(dt);
        busy |= self.launch_step(dt);
        if !busy {
            self.anim.stop();
        }
    }

    // ---- screen off
    // ---- alarm / timer ringing (taunus-clockd)
    fn ring_show(&mut self, arg: &str) {
        let v: serde_json::Value = serde_json::from_str(arg).unwrap_or_default();
        let timer = v["kind"] == "timer";
        let label = v["label"].as_str().unwrap_or("");
        let title = if timer {
            t!("shell.time-up")
        } else if label.is_empty() {
            t!("shell.alarm")
        } else {
            label.to_string()
        };
        eprintln!("taunus-shell: ringing: {title}");
        self.w.ring.set_heading(title.into());
        self.w.ring.set_can_snooze(!timer);
        self.w.ring.set_time(strftime("%H:%M").into());
        if self.nav.state == State::Off {
            self.screen_on();
        }
        let _ = self.w.ring.show();
        crate::keys::keys_soon();
        raise(self.w.ring.window());
        // the system bar stays visible above it
        self.raise_privacy_soon();
    }

    pub fn ring_hide(&mut self) {
        let _ = self.w.ring.hide();
        crate::keys::keys_soon();
    }

    fn ring_answer(&mut self, what: &str) {
        self.ring_hide();
        let what = what.to_string();
        std::thread::spawn(move || {
            if let Ok(mut s) = std::os::unix::net::UnixStream::connect(
                taunus_core::paths::runtime_dir().join("taunus-clockd.sock"),
            ) {
                use std::io::Write;
                let _ =
                    s.write_all(format!("{}\n", serde_json::json!({ "ring": what })).as_bytes());
            }
        });
    }

    fn screen_off(&mut self) {
        if !self.fire(Ev::ScreenOff) {
            return;
        }
        self.stage_dismiss();
        self.kbd_hide();
        self.applock_reset();
        self.launch_cancel();
        self.w.home.set_power_open(false);
        // while the always-on display is still fading out, the backlight is mid-way: the level to come back to
        // is the one it remembered, not the one on the way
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

// ------------------------------------------------------------------ background work

/// Scan .desktop files and icons off the UI thread, then fill the grid.
fn load_apps() {
    std::thread::spawn(move || {
        let enabled = Settings::load().launcher_apps();
        let mut list: Vec<apps::App> =
            apps::all().into_iter().filter(|a| a.in_launcher(&enabled)).collect();
        list.sort_by_key(|a| a.name.to_lowercase());
        let icons: Vec<Option<std::path::PathBuf>> = list
            .iter()
            .map(|a| a.icon.as_deref().and_then(|i| apps::icon_path(i, 96, ICON_THEMES)))
            .collect();
        let all = apps::all();
        let _ = slint::invoke_from_event_loop(move || {
            with(|sh| {
                sh.apps = all;
                let model = sh.w.home.get_apps();
                let same = model.row_count() == list.len()
                    && list.iter().enumerate().all(|(i, a)| {
                        model.row_data(i).is_some_and(|e| e.id == a.id && e.name == a.name)
                    });
                if same {
                    return;
                }
                let entries: Vec<AppEntry> = list
                    .iter()
                    .zip(icons)
                    .map(|(a, icon)| {
                        let img = icon.and_then(|p| slint::Image::load_from_path(&p).ok());
                        AppEntry {
                            id: a.id.clone().into(),
                            name: a.name.clone().into(),
                            has_icon: img.is_some(),
                            icon: img.unwrap_or_default(),
                        }
                    })
                    .collect();
                sh.w.home.set_apps(Rc::new(VecModel::from(entries)).into());
            });
        });
    });
}

/// the wallpaper asked for last: a render overtaken by a newer one is dropped
static LATEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// Once a minute: the next picture when its turn has come; pictures added to or taken from the Backgrounds folder
/// show without being asked for.
fn follow_backgrounds() {
    wp::rotate_if_due();
    let shown = LATEST.load(std::sync::atomic::Ordering::SeqCst);
    if shown != u64::MAX && wp::current_seed() != shown {
        load_wallpaper(false);
    }
}

/// Render (or take from the cache) the wallpaper off the UI thread, then recolour everything.
/// A new one: its colours are known at once (they come from the seed), so the UI recolours first and
/// the image fades in when it is rendered.
fn load_wallpaper(new: bool) {
    use std::sync::atomic::Ordering;
    let (w, h) = taunus_wl::screen_size().unwrap_or((1280, 800));
    std::thread::spawn(move || {
        let seed = if new { wp::new_seed() } else { wp::current_seed() };
        LATEST.store(seed, Ordering::SeqCst);
        // a picture's colours come from the picture: decoding it twice for a head start is not worth it
        if new && seed & wp::PICTURE == 0 {
            let look = Look::colours(seed);
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| sh.set_look(&look));
            });
        }
        let t = Instant::now();
        match Look::for_seed(seed, (w as usize, h as usize)) {
            Ok(_) if LATEST.load(Ordering::SeqCst) != seed => {}
            Ok(look) => {
                eprintln!("taunus-shell: wallpaper {seed} in {} ms", t.elapsed().as_millis());
                wp::prune_later(seed);
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.set_look(&look));
                });
            }
            Err(e) => eprintln!("taunus-shell: wallpaper {seed}: {e}"),
        }
    });
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(first) = args.first() {
        if CLI.contains(&first.as_str()) {
            let mut parts = vec![first[2..].to_string()];
            parts.extend(args[1..].iter().take(5).cloned());
            client(&parts.join(" "));
        }
        if first == "--help" || first == "-h" {
            println!(
                "{}",
                include_str!("main.rs")
                    .lines()
                    .take_while(|l| l.starts_with("//!"))
                    .map(|l| l.trim_start_matches("//!").trim_start_matches(' '))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            return;
        }
    }
    if control::send("ping") {
        eprintln!("taunus-shell is already running");
        std::process::exit(0); // 0: the autostart loop stops, it is not a crash
    }
    eprintln!("taunus-shell: {} build", taunus_core::build_type());
    // non-dumpable, before the first request to the auth service (the lock at start): other programs cannot read
    // this process's memory or trace it, and taunus-authd answers only a shell that is
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    taunus_core::paths::create_picture_dirs();
    // the device's rotation first: the surfaces start at the size the user sees
    rotate::apply();
    if let Err(e) = taunus_wl::init() {
        eprintln!("taunus-shell: wayland: {e}");
        std::process::exit(1);
    }
    // the boot screen's copy first: the screen is black from labwc's start until a surface is drawn
    let boot = boot::first_frame();
    let w = create_windows(boot);
    taunus_theme::follow_language();
    let s = Settings::load();
    let size =
        taunus_wl::screen_size().map(|(w, h)| (w as f32, h as f32)).unwrap_or((1280.0, 800.0));

    let proto = match proto::start(|ev| {
        let _ = slint::invoke_from_event_loop(move || {
            with(|sh| sh.on_proto(ev));
        });
    }) {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("taunus-shell: protocol connection: {e}");
            None
        }
    };
    if let Some(p) = &proto {
        eprintln!(
            "taunus-shell: apps connect through {}",
            p.sandbox.as_deref().unwrap_or("the main socket (no sandbox)")
        );
    }
    hide_cursor(proto.as_deref());

    let shell = Shell {
        nav: Nav::default(),
        stage: stage::Stage::new(),
        pill: stage::Pill::new(),
        kbd: osk::Kbd::new(&s),
        hud: overlays::Hud::new(),
        lock: overlays::Lock::default(),
        dialogs: overlays::Dialogs::default(),
        privacy: privacy::Privacy::new(&s),
        surface_color: slint::Color::from_rgb_u8(0x1b, 0x1e, 0x23),
        w,
        proto,
        size,
        tops: HashMap::new(),
        counter: 0,
        apps: Vec::new(),
        icons: HashMap::new(),
        thumbs: HashMap::new(),
        thumb_time: HashMap::new(),
        thumb_busy: Default::default(),
        thumb_front: None,
        quiet_until: Instant::now(),
        reconcile: None,
        anim: slint::Timer::default(),
        last_frame: None,
        backlight: hw::Backlight::new(),
        saved_light: None,
        pill_off: false,
        animations: s.animations(),
        tdtd: None,
        _timers: Vec::new(),
        ghosts: Vec::new(),
        ghost_seq: 0,
        bg_since: HashMap::new(),
        ending: Default::default(),
        launched: HashMap::new(),
        lifecycle_timers: Vec::new(),
        voice: voice::Panel::default(),
        media: media::Media::default(),
        companion: Default::default(),
        aod: aod::Aod::new(),
        launch: launch::Launch::new(),
        applock: applock::AppLock::default(),
        pc: passcode_state::Known::default(),
        boot: boot::Boot::default(),
        keys_owner: keys::Owner::None,
        last_home: None,
        opener: None,
    };
    SHELL.with(|c| *c.borrow_mut() = Some(shell));

    with(|sh| {
        let scale = s.text_scale();
        let anims = s.animations();
        let font = s.font();
        each_theme!(sh.w, |t| {
            taunus_theme::apply_text_scale!(t, scale);
            taunus_theme::apply_animations!(t, anims);
            taunus_theme::apply_font!(t, font);
        });
        let _ = taunus_core::settings::write_text_files(s.text_step());
        sh.w.home.set_show_fps(s.bool("show_fps") || std::env::var_os("TAUNUS_FPS").is_some());
        sh.w.home.on_open(|id, x, y, has_icon| {
            let id = id.to_string();
            later(move |sh| sh.open_app_from(&id, Some((x, y, has_icon))))
        });
        sh.w.home.on_settings(|x, y| later(move |sh| sh.open_settings_from(Some((x, y)))));
        // double tap on the background: the always-on display, if it is on (else nothing happens)
        sh.w.home.on_sleep(|| {
            later(|sh| {
                if sh.nav.state == State::Home
                    && Settings::load().aod().shows_at(taunus_core::time::minute_of_day())
                {
                    sh.screen_off();
                }
            })
        });
        sh.w.home.on_power(|what| {
            let what = what.to_string();
            later(move |sh| match what.as_str() {
                "screenoff" => sh.screen_off(),
                other => {
                    // the menu tap was the confirmation
                    let (cmd, arg) = match other {
                        "reboot" => ("reboot", None),
                        // only offered in debug builds; a release shell never acts on it
                        "recovery" if taunus_core::DEBUG_BUILD => ("reboot", Some("recovery")),
                        "recovery" => return,
                        _ => ("poweroff", None),
                    };
                    power::run(cmd, arg);
                }
            })
        });
        sh.setup_keys();
        remotes::start();
        quickshare::start();
        taunus_quickshare::keep();
        sh.setup_stage();
        sh.setup_kbd();
        sh.setup_overlays();
        sh.setup_privacy();
        sh.setup_voice();
        sh.setup_media();
        sh.setup_aod();
        sh.setup_launch();
        sh.setup_applock();
        sh.setup_companion();
        sh.w.ring.on_stop(|| later(|sh| sh.ring_answer("stop")));
        sh.w.ring.on_snooze(|| later(|sh| sh.ring_answer("snooze")));

        let _ = sh.w.home.show();
        // TV: no touch gestures, so no pill (the remote's Home key goes home)
        if taunus_core::form::form_factor() != taunus_core::form::FormFactor::Tv {
            let _ = sh.w.pill.show();
        }
        sh.update_chrome();
        sh.apply_pill_input();
        input(sh.w.hud.window(), Some(&[]));
        if s.developer() || taunus_core::DEBUG_BUILD {
            sh.start_tdtd();
        }
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            with(|sh| {
                sh.refresh_thumbs();
                sh.reap();
            });
        });
        sh._timers.push(t);
        sh.lock_now(); // boot: locked when a passcode is set
    });
    // the system bar last: its surface starts on top of the other overlays
    with(|sh| {
        let _ = sh.w.privacy.show();
        sh.privacy_apply_input();
    });
    taunus_devtools::serve("taunus-shell");
    let weak = SHELL.with(|c| c.borrow().as_ref().map(|s| s.w.home.as_weak())).unwrap();
    let _fps = taunus_perf::attach(weak.upgrade().unwrap().window(), "shell", move |t| {
        if let Some(ui) = weak.upgrade() {
            ui.set_fps(t);
        }
    });
    clock_tick();
    load_apps();
    load_wallpaper(false);
    overlays::start_hwkeys();
    privacy::start_sensors();
    listen();
    listen_auth();
    slint::Timer::single_shot(Duration::from_secs(2), || {
        with(|sh| sh.developer_root_boot());
    });
    with(|sh| sh.boot_start());

    if let Err(e) = slint::run_event_loop_until_quit() {
        eprintln!("taunus-shell: {e}");
    }
}

/// labwc shows its cursor from the start, in the middle of a touch screen. Without a mouse the shell presses the
/// key labwc's rc.xml binds to HideCursor (KEY_F18 = XF86Launch9 in the keymap); a mouse moving brings it back.
fn hide_cursor(proto: Option<&proto::Proto>) {
    const KEY_F18: u32 = 188;
    if let Some(p) = proto.filter(|_| !hw::mouse_present()) {
        p.tap(KEY_F18, 0);
        eprintln!("taunus-shell: no mouse: cursor hidden");
    }
}

/// The USB network (taunus-usb's gadget) has a computer on the other end.
fn usb_link_up() -> bool {
    std::fs::read_to_string("/sys/class/net/usb0/carrier").is_ok_and(|c| c.trim() == "1")
}
