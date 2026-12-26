//! Smooth organic shapes.
use crate::Rng;

/// The outline of one glass pane.
pub(crate) struct Blob {
    cx: f32,
    cy: f32,
    r: f32,
    ang: f32,
    stretch: f32,
    harm: [(f32, f32); 4],
}

impl Blob {
    // 6.28, not TAU: the exact value is part of what a seed looks like
    #[allow(clippy::approx_constant)]
    pub(crate) fn new(cx: f32, cy: f32, r: f32, rng: &mut Rng) -> Blob {
        let ang = rng.uniform(0.0, 6.28);
        let stretch = rng.uniform(1.0, 1.8);
        let mut harm = [(0.0, 0.0); 4];
        for (i, k) in (2..6).enumerate() {
            harm[i] =
                (rng.uniform(0.10, 0.26) / ((k - 1) as f32).powf(0.6), rng.uniform(0.0, 6.28));
        }
        Blob { cx, cy, r, ang, stretch, harm }
    }
    /// Smooth organic blob: radius wobbling with a few low harmonics, stretched and rotated.
    pub(crate) fn mask(&self, x: f32, y: f32) -> f32 {
        let (s, c) = self.ang.sin_cos();
        let (dx, dy) = (x - self.cx, y - self.cy);
        let (u, v) = ((dx * c + dy * s) / self.stretch, -dx * s + dy * c);
        let (theta, rho) = (v.atan2(u), u.hypot(v));
        let mut r = 1.0;
        for (k, (a, ph)) in self.harm.iter().enumerate() {
            r += a * ((k + 2) as f32 * theta + ph).cos();
        }
        (0.5 - (rho - self.r * r)).clamp(0.0, 1.0)
    }
    /// Farthest a pixel of the blob can be from its centre.
    pub(crate) fn extent(&self) -> f32 {
        self.r * (1.0 + self.harm.iter().map(|h| h.0).sum::<f32>()) * self.stretch.max(1.0) + 1.0
    }
}
