//! Springs and gesture math (ported from ui.py; same constants, same feel).

/// px a finger must move before it counts as a drag (not a tap)
pub const SLOP: f32 = 10.0;

pub fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    v.max(lo).min(hi)
}
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// Rubber band past an edge: follows the finger at first, then resists.
pub fn rubber(over: f32, limit: f32) -> f32 {
    if over <= 0.0 {
        0.0
    } else {
        limit * (1.0 - 1.0 / (over * 0.55 / limit + 1.0))
    }
}
/// Distance a fling travels with iOS scroll deceleration (`rate` per ms).
pub fn project(velocity_px_ms: f32, rate: f32) -> f32 {
    velocity_px_ms * rate / (1.0 - rate)
}

/// Damped spring. `response` = period in seconds, `damping` 1 = no overshoot. Retargeting keeps
/// the velocity, so a gesture hands its speed to the animation and animations can be interrupted.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    pub velocity: f32,
    pub response: f32,
    pub damping: f32,
    pub eps: f32,
}

impl Spring {
    pub fn new(value: f32, response: f32, damping: f32, eps: f32) -> Spring {
        Spring { value, target: value, velocity: 0.0, response, damping, eps }
    }
    pub fn snap(&mut self, value: f32, velocity: f32) {
        self.value = value;
        self.target = value;
        self.velocity = velocity;
    }
    pub fn to(&mut self, target: f32, response: Option<f32>, velocity: Option<f32>) {
        self.target = target;
        if let Some(r) = response {
            self.response = r;
        }
        if let Some(v) = velocity {
            self.velocity = v;
        }
    }
    pub fn step(&mut self, dt: f32) {
        let w = 2.0 * std::f32::consts::PI / self.response;
        let (k, c) = (w * w, 2.0 * self.damping * w);
        let n = (dt / 0.004) as u32 + 1;
        let h = dt / n as f32;
        for _ in 0..n {
            self.velocity += (-k * (self.value - self.target) - c * self.velocity) * h;
            self.value += self.velocity * h;
        }
    }
    pub fn settled(&self) -> bool {
        (self.value - self.target).abs() < self.eps && self.velocity.abs() < self.eps * 10.0
    }
    pub fn finish(&mut self) {
        self.value = self.target;
        self.velocity = 0.0;
    }
}

impl Default for Spring {
    fn default() -> Self {
        Spring::new(0.0, 0.3, 1.0, 0.5)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

/// One-finger drag with velocity: least-squares fit over the last 80 ms of samples.
/// `axis` stays None until the finger moved SLOP px (None at release = a tap), then locks.
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    samples: std::collections::VecDeque<(f64, f32, f32)>,
    pub x0: f32,
    pub y0: f32,
    pub dx: f32,
    pub dy: f32,
    /// px/ms
    pub vx: f32,
    pub vy: f32,
    pub axis: Option<Axis>,
    t_begin: f64,
    arrived: f64,
    pub down: bool,
}

impl Tracker {
    /// `t_ms`: event time in ms (any monotonic clock).
    pub fn begin(&mut self, x: f32, y: f32, t_ms: f64) {
        *self = Tracker { x0: x, y0: y, down: true, t_begin: t_ms, ..Default::default() };
        self.sample(0.0, 0.0, t_ms);
    }
    pub fn moved(&mut self, x: f32, y: f32, t_ms: f64) {
        if self.down {
            self.sample(x - self.x0, y - self.y0, t_ms);
        }
    }
    pub fn end(&mut self, x: f32, y: f32, t_ms: f64) {
        if self.down {
            self.sample(x - self.x0, y - self.y0, t_ms);
            self.down = false;
        }
    }
    pub fn elapsed_ms(&self, now_ms: f64) -> f64 {
        now_ms - self.t_begin
    }
    /// Current speed, 0 when the finger sat still for 90 ms.
    pub fn speed_now(&self, now_ms: f64) -> f32 {
        if now_ms - self.arrived > 90.0 {
            0.0
        } else {
            self.vx.hypot(self.vy)
        }
    }
    fn sample(&mut self, dx: f32, dy: f32, t: f64) {
        self.arrived = t;
        if self.samples.len() == 32 {
            self.samples.pop_front();
        }
        self.samples.push_back((t, dx, dy));
        self.dx = dx;
        self.dy = dy;
        let pts: Vec<_> = self.samples.iter().filter(|s| t - s.0 <= 80.0).copied().collect();
        self.vx = 0.0;
        self.vy = 0.0;
        if pts.len() >= 2 {
            let n = pts.len() as f64;
            let mt = pts.iter().map(|p| p.0).sum::<f64>() / n;
            let den: f64 = pts.iter().map(|p| (p.0 - mt).powi(2)).sum();
            if den > 0.0 {
                let mx = pts.iter().map(|p| p.1 as f64).sum::<f64>() / n;
                let my = pts.iter().map(|p| p.2 as f64).sum::<f64>() / n;
                self.vx =
                    (pts.iter().map(|p| (p.0 - mt) * (p.1 as f64 - mx)).sum::<f64>() / den) as f32;
                self.vy =
                    (pts.iter().map(|p| (p.0 - mt) * (p.2 as f64 - my)).sum::<f64>() / den) as f32;
            }
        }
        if self.axis.is_none() && dx.hypot(dy) > SLOP {
            self.axis = Some(if dy.abs() >= dx.abs() { Axis::Y } else { Axis::X });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spring_settles_without_overshoot() {
        let mut s = Spring::new(0.0, 0.3, 1.0, 0.5);
        s.to(100.0, None, None);
        let mut max: f32 = 0.0;
        for _ in 0..120 {
            s.step(1.0 / 60.0);
            max = max.max(s.value);
        }
        assert!(s.settled() && max <= 100.01, "{s:?} max {max}");
    }
    #[test]
    fn tracker_velocity_and_axis() {
        let mut t = Tracker::default();
        t.begin(100.0, 500.0, 0.0);
        for i in 1..=6 {
            t.moved(100.0, 500.0 - 10.0 * i as f32, i as f64 * 10.0);
        }
        assert_eq!(t.axis, Some(Axis::Y));
        assert!((t.vy + 1.0).abs() < 1e-3, "vy {}", t.vy);
        assert_eq!(t.speed_now(200.0), 0.0);
        let mut tap = Tracker::default();
        tap.begin(0.0, 0.0, 0.0);
        tap.end(3.0, 2.0, 50.0);
        assert_eq!(tap.axis, None);
    }
    #[test]
    fn helpers() {
        assert_eq!(rubber(-5.0, 100.0), 0.0);
        assert!(rubber(1000.0, 100.0) < 100.0);
        assert!((project(1.0, 0.998) - 499.0).abs() < 0.5);
    }
}
