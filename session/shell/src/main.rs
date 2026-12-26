//! taunus-shell: the device's touch shell on labwc. One process, one layer surface per job:
//!
//!   home        background layer: wallpaper (sharp; blurred behind apps), clock, app grid,
//!               settings button
//!   pill        bottom edge, over apps: swipe up = Home, swipe up and hold = Recents,
//!               flick sideways = previous app
//!   stage       what moves during the swipe-up: the app shrinking into its card, the Recents
//!               carousel
//!   keyboard    on-screen keyboard (floating or docked), types through virtual-keyboard, shows
//!               itself when an app's text field takes focus (input-method)
//!   hud         info banner from the top (volume, mute switch, camera cover)
//!   privacy     system bar on a screen edge: microphone / camera / location in use, developer mode
//!   lock        passcode lock (boot, screen off)
//!   dialog      questions over everything (developer mode, USB debugging, rooted debugging)
//!   blackout    screen off
//!   aod         always-on display (screen off with a clock, if enabled)
//!   auth        app lock: the passcode before a locked app shows
//!
//! Control a running shell (as the session user), same commands as the socket:
//!   taunus-shell --home | --recents | --settings [page] | --textsize <0-4>
//!                --kbd show|hide|toggle
//!                --open <desktop id> | --state | --lock | --screenoff | --sync 0-100|done|off
//!                --hud test|volume|long | --media test|off
//!                --privacy toggle|sim mic,camera,location|off | --bar on|off|left|right
//!                --fps on|off | --wallpaper new | --developer ask|off|root ask|root off
//!                --kstate | --ktouch down|move|up <id> <x> <y>
//!                --sim home|hold|cancel [seconds held]
//!                --key home|volume-up|volume-down|mute|power (labwc's keybinds) | --back
//!                --vkey <evdev code>
//!
//! Navigation is the state machine in taunus-nav: every action asks it first and is dropped if the
//! current state does not allow it.
taunus_i18n::load!();
#[macro_use]
mod windows;
mod aod;
mod applock;
mod appopen;
mod boot;
mod capture;
mod clock;
mod commands;
mod companion;
mod developer;
mod frame;
mod keys;
mod launch;
mod lifecycle;
mod look;
mod media;
mod navigation;
mod osk;
mod overlays;
mod passcode_state;
mod power;
mod privacy;
mod proto;
mod quickshare;
mod remotes;
mod report;
mod ring;
mod rotate;
mod screen;
mod stage;
mod startup;
mod syncscreen;
mod syskeys;
mod thumbs;
mod toplevels;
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
    // non-dumpable, before the first request to the auth service (the lock at start): other
    // programs cannot read this process's memory or trace it, and taunus-authd answers only a shell
    // that is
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
    startup::hide_cursor(proto.as_deref());

    let shell = Shell::new(w, proto, size, &s);
    SHELL.with(|c| *c.borrow_mut() = Some(shell));

    with(|sh| sh.start(&s));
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
    clock::clock_tick();
    appopen::load_apps();
    look::load_wallpaper(false);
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
