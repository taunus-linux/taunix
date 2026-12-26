//! Colours, the wallpaper palette and the UI scheme derived from it.
use crate::Rng;

pub type Rgb = [f32; 3];

pub fn hsv(h: f32, s: f32, v: f32) -> Rgb {
    let h = h.rem_euclid(1.0) * 6.0;
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// WCAG relative luminance of an sRGB colour.
pub fn luminance(c: Rgb) -> f32 {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

pub fn hex(c: Rgb) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// Base hues that stay clean when frosted (no muddy olive / brown): coral, rose, orchid, violet,
/// indigo, azure, teal.
pub const BASE_HUES: [f32; 7] = [0.01, 0.95, 0.85, 0.75, 0.66, 0.58, 0.50];

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// main hue, 0..1
    pub hue: f32,
    pub bg: Rgb,
    /// the three colours of the frame
    pub trio: [Rgb; 3],
    /// how often each is used for shapes (the complementary accent sparingly)
    pub weights: [usize; 3],
}

impl Palette {
    /// Shape colours with their weights expanded (what the renderer picks from).
    pub fn shapes(&self) -> Vec<Rgb> {
        self.trio.iter().zip(self.weights).flat_map(|(c, w)| std::iter::repeat_n(*c, w)).collect()
    }
}

/// Three colours that belong together, plus a deep background in the main hue.
/// Analogous (base ± 0.07, equal weight) or accent (base, neighbour, complement used sparingly).
pub fn palette(rng: &mut Rng) -> Palette {
    let h0 = BASE_HUES[rng.below(BASE_HUES.len())] + rng.uniform(-0.015, 0.015);
    let (sat, val) = (rng.uniform(0.46, 0.62), rng.uniform(0.90, 0.98));
    let (offs, weights) =
        if rng.f() < 0.5 { ([0.0, 0.07, -0.07], [1, 1, 1]) } else { ([0.0, 0.06, 0.5], [2, 2, 1]) };
    let mut trio = [[0.0; 3]; 3];
    for (i, o) in offs.iter().enumerate() {
        trio[i] = hsv(h0 + o, sat + rng.uniform(-0.04, 0.04), val + rng.uniform(-0.03, 0.02));
    }
    let bg = hsv(h0, rng.uniform(0.55, 0.68), rng.uniform(0.22, 0.30));
    Palette { hue: h0.rem_euclid(1.0), bg, trio, weights }
}

/// UI colours derived from a wallpaper: tinted dark surfaces and an accent that keeps ≥ 4.5:1
/// contrast on them.
#[derive(Clone, Debug, PartialEq)]
pub struct Scheme {
    pub accent: Rgb,
    /// text/icons on the accent
    pub on_accent: Rgb,
    pub background: Rgb,
    pub surface: Rgb,
    pub surface_high: Rgb,
}

pub fn scheme(p: &Palette) -> Scheme {
    let h = p.hue;
    let background = hsv(h, 0.30, 0.075);
    let surface = hsv(h, 0.22, 0.13);
    let surface_high = hsv(h, 0.18, 0.19);
    let mut accent = hsv(h, 0.45, 0.80);
    let mut v = 0.80;
    while contrast(accent, surface_high) < 4.5 && v < 1.0 {
        v += 0.01;
        accent = hsv(h, 0.45 - (v - 0.8), v);
    }
    let on_accent = if contrast([0.0; 3], accent) >= contrast([1.0; 3], accent) {
        hsv(h, 0.6, 0.12)
    } else {
        [1.0; 3]
    };
    Scheme { accent, on_accent, background, surface, surface_high }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheme_contrast() {
        for seed in 0..200 {
            let p = palette(&mut Rng::new(seed));
            let s = scheme(&p);
            assert!(contrast(s.accent, s.surface_high) >= 4.5, "seed {seed}: {}", hex(s.accent));
            assert!(contrast(s.on_accent, s.accent) >= 4.5, "seed {seed}");
        }
    }
}
