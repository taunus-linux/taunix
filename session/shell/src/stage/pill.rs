//! The pill at the bottom edge: the finger that drives Home, Recents and the app switch.
use crate::{clamp01, now_ms, with, Shell, HOLD_MIN_PX, HOLD_SPEED, HOLD_TIME, HOME_PROJECTED};
use std::rc::Rc;
use std::time::{Duration, Instant};
use taunus_core::motion::{project, Axis, Spring, Tracker};
use taunus_nav::Event as Ev;
use taunus_wl::Touch;

/// Pulling the bar down this far (px) after Recents opened, finger still down, closes Recents
/// again.
const REVERT_PX: f32 = 40.0;

/// The finger on the pill: a real touch (Tracker) or the scripted one (`--sim`).
#[derive(Clone, Copy, Default)]
struct Finger {
    dx: f32,
    dy: f32,
    vx: f32,
    vy: f32,
    axis: Option<Axis>,
    down: bool,
    cancelled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillState {
    Idle,
    Drag,
    Recents,
    /// swiping up while Recents is open: Home on release
    RecentsUp,
    Side,
    Ignore,
    /// swiping up while Now Playing is open: it shrinks into its chip (media.rs)
    Media,
}

pub struct Pill {
    p: Spring,
    state: PillState,
    moving: Instant,
    poll: Option<slint::Timer>,
    trk: Tracker,
    f: Finger,
    sim: bool,
    last: (f32, f32),
    /// the finger's travel (dy) when Recents opened or at its highest since: pulling down REVERT_PX
    /// from there goes back
    open_dy: f32,
}

impl Pill {
    pub fn new() -> Pill {
        Pill {
            p: Spring::new(0.0, 0.25, 1.0, 0.002),
            state: PillState::Idle,
            moving: Instant::now(),
            poll: None,
            trk: Tracker::default(),
            f: Finger::default(),
            sim: false,
            last: (0.0, 0.0),
            open_dy: 0.0,
        }
    }
}

impl Shell {
    // ---- the pill
    pub(super) fn pill_touch(&mut self, t: Touch) {
        if self.pill.sim || (self.pill_off && matches!(t, Touch::Down { .. })) {
            return;
        }
        let ms = now_ms();
        match t {
            Touch::Down { x, y, .. } => {
                self.pill.trk.begin(x, y, ms);
                self.pill.last = (x, y);
                self.pill_sync_finger(false);
                self.nav_begin();
            }
            Touch::Move { x, y, .. } => {
                self.pill.trk.moved(x, y, ms);
                self.pill.last = (x, y);
                self.pill_sync_finger(false);
                self.nav_move();
            }
            Touch::Up { .. } | Touch::Cancel => {
                let (x, y) = self.pill.last;
                self.pill.trk.end(x, y, ms);
                self.pill_sync_finger(matches!(t, Touch::Cancel));
                self.nav_end();
            }
        }
    }

    pub(super) fn pill_sync_finger(&mut self, cancelled: bool) {
        let t = &self.pill.trk;
        self.pill.f = Finger {
            dx: t.dx,
            dy: t.dy,
            vx: t.vx,
            vy: t.vy,
            axis: t.axis,
            down: t.down,
            cancelled,
        };
    }

    pub(super) fn pill_speed(&self) -> f32 {
        if self.pill.sim {
            self.pill.f.vx.hypot(self.pill.f.vy)
        } else {
            self.pill.trk.speed_now(now_ms())
        }
    }

    pub(super) fn nav_begin(&mut self) {
        self.pill.state = PillState::Idle;
        self.pill.moving = Instant::now();
        self.pill.p.to(0.3, Some(0.12), None);
        self.animate();
    }

    pub(super) fn nav_move(&mut self) {
        let f = self.pill.f;
        // Recents opened by holding, finger still on the bar: pulling it down again undoes that
        if self.pill.state == PillState::Recents && f.down && !f.cancelled {
            self.pill.open_dy = self.pill.open_dy.min(f.dy);
            if f.dy > self.pill.open_dy + REVERT_PX && self.fire(Ev::Close) {
                if self.fire(Ev::DragStart) {
                    self.pill.state = PillState::Drag;
                    let front = self.front();
                    self.stage_back_to_drag(front);
                    self.pill.moving = Instant::now();
                    let t = slint::Timer::default();
                    t.start(slint::TimerMode::Repeated, Duration::from_millis(25), || {
                        with(|sh| sh.nav_poll());
                    });
                    self.pill.poll = Some(t);
                } else {
                    self.pill.state = PillState::Ignore;
                    self.stage_close(None);
                }
            }
        }
        if self.pill.state == PillState::Idle && f.axis.is_some() {
            if f.axis == Some(Axis::Y) && f.dy < 0.0 && self.media_visible() {
                // like an app: the bar takes it away, home is under it
                self.pill.state = PillState::Media;
            } else if f.axis == Some(Axis::Y)
                && f.dy < 0.0
                && self.nav.state == taunus_nav::State::Recents
            {
                // pulling the bar up always goes Home, also from Recents
                self.pill.state = PillState::RecentsUp;
            } else if f.axis == Some(Axis::Y) && f.dy < 0.0 {
                if self.fire(Ev::DragStart) {
                    self.snapshot_front();
                    self.kbd_hide();
                    self.pill.state = PillState::Drag;
                    let front = self.front();
                    self.drag_begin(front);
                    let t = slint::Timer::default();
                    t.start(slint::TimerMode::Repeated, Duration::from_millis(25), || {
                        with(|sh| sh.nav_poll());
                    });
                    self.pill.poll = Some(t);
                } else {
                    self.pill.state = PillState::Ignore;
                }
            } else {
                self.pill.state =
                    if f.axis == Some(Axis::X) { PillState::Side } else { PillState::Ignore };
            }
        }
        if matches!(self.pill.state, PillState::Drag | PillState::RecentsUp | PillState::Media) {
            if self.pill.state == PillState::Drag {
                self.drag_update(f.dx, f.dy);
            }
            if self.pill.state == PillState::Media {
                self.media_drag(f.dy);
            }
            self.pill.p.snap(clamp01(-f.dy / 160.0), 0.0);
            self.w.pill.set_p(self.pill.p.value);
        }
    }

    /// Swipe up and hold: the finger slowed to a stop (or sits still) -> Recents.
    pub(super) fn nav_poll(&mut self) {
        if self.pill.state != PillState::Drag || !self.pill.f.down {
            self.pill.poll = None;
            return;
        }
        let now = Instant::now();
        if self.pill_speed() > HOLD_SPEED {
            self.pill.moving = now;
        } else if -self.pill.f.dy > HOLD_MIN_PX
            && (now - self.pill.moving).as_secs_f32() > HOLD_TIME
            && self.fire(Ev::Hold)
        {
            self.pill.state = PillState::Recents;
            self.pill.open_dy = self.pill.f.dy;
            self.pill.p.to(0.0, Some(0.25), None);
            self.stage_open_recents();
            self.pill.poll = None;
        }
    }

    pub(super) fn nav_end(&mut self) {
        self.pill.poll = None;
        self.pill.p.to(0.0, Some(0.28), None);
        self.animate();
        let f = self.pill.f;
        match self.pill.state {
            PillState::Drag => {
                if !f.cancelled && f.dy + project(f.vy, 0.998) < -HOME_PROJECTED {
                    self.fire(Ev::ReleaseHome);
                    self.go_home(true);
                    self.drag_end(true, f.vy);
                } else {
                    self.fire(Ev::ReleaseCancel);
                    self.drag_end(false, f.vy);
                }
            }
            PillState::RecentsUp
                if !f.cancelled && f.dy + project(f.vy, 0.998) < -HOME_PROJECTED =>
            {
                self.go_home(false)
            }
            PillState::Media => self.media_release(f.dy, f.vy, project(f.vy, 0.998), f.cancelled),
            PillState::Side
                if !f.cancelled
                    && (f.dx + project(f.vx, 0.99)).abs() > 260.0
                    && f.vx.abs() > 0.3 =>
            {
                self.quick_switch()
            }
            _ => {}
        }
        self.pill.state = PillState::Idle;
    }

    pub fn pill_step(&mut self, dt: f32) -> bool {
        if self.pill.p.settled() {
            return false;
        }
        self.pill.p.step(dt);
        self.w.pill.set_p(self.pill.p.value.clamp(0.0, 1.2));
        true
    }

    /// Scripted finger for testing the gestures without touching: home | hold | cancel, then
    /// release after `hold` seconds of standing still.
    pub fn simulate(&mut self, what: &str, hold: f32) {
        let (travel, dur) = match what {
            "home" => (-420.0, 0.25),
            "hold" => (-230.0, 0.22),
            "cancel" => (-70.0, 0.3),
            _ => return,
        };
        self.pill.sim = true;
        self.pill.f = Finger { down: true, ..Default::default() };
        self.nav_begin();
        let t0 = Instant::now();
        let last = std::cell::Cell::new((0.0f32, t0));
        let timer = Rc::new(slint::Timer::default());
        let keep = timer.clone();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            let now = Instant::now();
            let el = (now - t0).as_secs_f32();
            let dy = travel * clamp01(el / dur);
            let (ldy, lt) = last.get();
            let vy = (dy - ldy) / ((now - lt).as_secs_f32() * 1000.0).max(1.0);
            last.set((dy, now));
            let finished = el >= dur + hold;
            with(|sh| {
                sh.pill.f.dy = dy;
                sh.pill.f.vy = vy;
                sh.pill.f.axis = Some(Axis::Y);
                sh.nav_move();
                if finished {
                    sh.pill.f.vy = if hold == 0.0 { travel / (dur * 1000.0) } else { 0.0 };
                    sh.pill.f.down = false;
                    sh.nav_end();
                    sh.pill.sim = false;
                }
            });
            if finished {
                keep.stop();
            }
        });
        // the timer keeps itself alive through the closure's Rc until it stops
        std::mem::forget(timer);
    }
}
