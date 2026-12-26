//! The end of the boot screen. taunus-splash draws on the framebuffer until labwc takes the screen,
//! and labwc shows black until a client draws. So the shell's first surface is a copy of the boot
//! screen: drawn before anything else is set up, then put on top of every surface (a layer surface
//! that changes layer lands on top of the new one). Once the lock screen (or home) is drawn with
//! its wallpaper it completes the bar and fades into them.
use crate::{layer_of, layer_spec, make, with, Anchor, BootWindow, LayerKind, Shell};
use slint::ComponentHandle;
use std::time::{Duration, Instant};

/// taunus-splash's bar when labwc took over (it keeps it there): the copy goes on from there.
const FILL: &str = "/run/taunus-splash.fill";
/// The shell is up: taunus-splash ends. Already there = the shell restarted, there is no boot
/// screen to continue.
pub const READY: &str = "/tmp/taunus-ready";
/// Leaves by then even if the wallpaper or the auth service have not answered.
const LATEST: Duration = Duration::from_secs(4);

pub struct Boot {
    /// when the wallpaper came (it cross-fades in for taunus_theme::fade::WALLPAPER)
    pub look: Option<Instant>,
    started: Instant,
    finishing: bool,
    _timers: Vec<slint::Timer>,
}

impl Default for Boot {
    fn default() -> Self {
        Boot { look: None, started: Instant::now(), finishing: false, _timers: Vec::new() }
    }
}

/// Show the copy and return once the compositor has its first frame (None when the shell
/// restarted).
pub fn first_frame() -> Option<BootWindow> {
    if std::path::Path::new(READY).exists() {
        return None;
    }
    // the top layer for now: overlay surfaces created later would stack above it (see on_top)
    let w = make(layer_spec(LayerKind::Top, Anchor::all(), "taunus-boot"), BootWindow::new);
    let fill = std::fs::read_to_string(FILL)
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(0.9);
    w.set_fill(fill.clamp(0.0, 0.99));
    let _ = w.show();
    let weak = w.as_weak();
    let since = Instant::now();
    let t = slint::Timer::default();
    t.start(slint::TimerMode::Repeated, Duration::from_millis(4), move || {
        let drawn = weak.upgrade().and_then(|w| layer_of(w.window())).is_some_and(|l| l.drawn());
        if drawn || since.elapsed() > Duration::from_millis(1500) {
            let _ = slint::quit_event_loop();
        }
    });
    if let Err(e) = slint::run_event_loop_until_quit() {
        eprintln!("taunus-shell: boot screen: {e}");
    }
    // uptime: against labwc's start (/proc/<pid>/stat) it tells how long the screen was black
    let up = std::fs::read_to_string("/proc/uptime").unwrap_or_default();
    eprintln!(
        "taunus-shell: boot screen up after {} ms (uptime {})",
        since.elapsed().as_millis(),
        up.split_whitespace().next().unwrap_or("?")
    );
    Some(w)
}

/// After every other surface exists: above all of them.
pub fn on_top(w: &BootWindow) {
    if let Some(l) = layer_of(w.window()) {
        l.update(|s| s.layer = LayerKind::Overlay);
    }
}

impl Shell {
    pub fn boot_start(&mut self) {
        if self.w.boot.is_none() {
            // no boot screen of ours: the splash (if any) ends once home is up
            slint::Timer::single_shot(Duration::from_millis(1200), || {
                crate::report::check(READY, std::fs::write(READY, ""));
            });
            return;
        }
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(50), || {
            with(|sh| sh.boot_check());
        });
        self.boot._timers.push(t);
    }

    /// Ready when the wallpaper is in and the auth service said whether the lock stays.
    fn boot_check(&mut self) {
        if self.boot.finishing || self.w.boot.is_none() {
            return;
        }
        let known = self.pc.get().is_some();
        if known {
            self.lock_tick(); // no passcode: the lock goes before anyone sees it
        }
        let wallpaper_in =
            self.boot.look.is_some_and(|t| t.elapsed() >= taunus_theme::fade::WALLPAPER);
        if !(known && wallpaper_in) && self.boot.started.elapsed() < LATEST {
            return;
        }
        self.boot.finishing = true;
        if let Some(w) = &self.w.boot {
            w.set_fill(1.0);
        }
        // the bar completes (300 ms), then the screen fades (450 ms)
        slint::Timer::single_shot(Duration::from_millis(350), || {
            with(|sh| {
                if let Some(w) = &sh.w.boot {
                    w.set_leaving(true);
                }
            });
        });
        slint::Timer::single_shot(Duration::from_millis(850), || {
            with(|sh| {
                if let Some(w) = sh.w.boot.take() {
                    let _ = w.hide();
                }
                sh.boot._timers.clear();
                eprintln!(
                    "taunus-shell: boot screen done after {} ms",
                    sh.boot.started.elapsed().as_millis()
                );
            });
            crate::report::check(READY, std::fs::write(READY, ""));
        });
    }
}
