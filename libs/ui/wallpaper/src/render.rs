//! The renderer: seeded random numbers, palette and UI scheme, blur, and the glass wallpaper itself.
//! Pure computation (no files, no settings), so it also builds for the web page (tools/wallpaper-web).
use crate::par::*;

pub type Rgb = [f32; 3];

// ---------------------------------------------------------------- random numbers

/// SplitMix64: tiny, fast, good enough for art.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x5EED_7A0_0E1C_0DE)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// [0, 1)
    pub fn f(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn uniform(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }
    pub fn below(&mut self, n: usize) -> usize {
        ((self.f() * n as f32) as usize).min(n - 1)
    }
}

/// Per-pixel hash noise in [-1, 1] (parallel friendly, deterministic).
fn hash_noise(seed: u64, x: u32, y: u32) -> f32 {
    let mut z = seed ^ ((x as u64) << 32 | y as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // sum of two uniforms: triangular, close enough to a normal at this amplitude
    let a = (z & 0xFFFF) as f32 / 65535.0;
    let b = ((z >> 16) & 0xFFFF) as f32 / 65535.0;
    a + b - 1.0
}

// ---------------------------------------------------------------- colour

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
        self.trio
            .iter()
            .zip(self.weights)
            .flat_map(|(c, w)| std::iter::repeat(*c).take(w))
            .collect()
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

// ---------------------------------------------------------------- planes and blur

/// Gaussian blur of a w×h plane, approximated by three box blurs (edge pixels repeat).
pub fn gauss(a: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma <= 0.0 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0.0f32; a.len()];
    for r in box_radii(sigma) {
        box_h(a, &mut tmp, w, r);
        box_v(&tmp, a, w, h, r);
    }
}

fn box_radii(sigma: f32) -> [usize; 3] {
    // Kovesi, "Fast almost-Gaussian filtering"
    let n = 3.0;
    let wi = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = wi.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wl = wl.max(1);
    let wu = wl + 2;
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n)
        / (-4.0 * wl as f32 - 4.0))
        .round() as i32;
    let mut out = [0; 3];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (if (i as i32) < m { wl } else { wu } as usize - 1) / 2;
    }
    out
}

fn box_h(src: &[f32], dst: &mut [f32], w: usize, r: usize) {
    let inv = 1.0 / (2 * r + 1) as f32;
    dst.par_chunks_mut(w).zip(src.par_chunks(w)).for_each(|(d, s)| {
        let at = |i: isize| s[i.clamp(0, w as isize - 1) as usize];
        let mut acc: f32 = (-(r as isize)..=r as isize).map(at).sum();
        for x in 0..w {
            d[x] = acc * inv;
            acc += at(x as isize + r as isize + 1) - at(x as isize - r as isize);
        }
    });
}

fn box_v(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize) {
    let inv = 1.0 / (2 * r + 1) as f32;
    let cols = 64;
    let starts: Vec<usize> = (0..w).step_by(cols).collect();
    // each task owns a band of columns; dst is written through a raw pointer (bands do not overlap)
    let dp = dst.as_mut_ptr() as usize;
    starts.par_iter().for_each(|&x0| {
        let x1 = (x0 + cols).min(w);
        let row = |y: isize| &src[y.clamp(0, h as isize - 1) as usize * w..][x0..x1];
        let mut acc = vec![0.0f32; x1 - x0];
        for y in -(r as isize)..=r as isize {
            for (a, v) in acc.iter_mut().zip(row(y)) {
                *a += v;
            }
        }
        for y in 0..h {
            let out = unsafe {
                std::slice::from_raw_parts_mut((dp as *mut f32).add(y * w + x0), x1 - x0)
            };
            let (add, sub) = (row(y as isize + r as isize + 1), row(y as isize - r as isize));
            for i in 0..out.len() {
                out[i] = acc[i] * inv;
                acc[i] += add[i] - sub[i];
            }
        }
    });
}

/// np.gradient: central differences inside, one-sided at the edges. Returns (gy, gx).
fn gradient(a: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let mut gy = vec![0.0; a.len()];
    let mut gx = vec![0.0; a.len()];
    gy.par_chunks_mut(w).zip(gx.par_chunks_mut(w)).enumerate().for_each(|(y, (ry, rx))| {
        for x in 0..w {
            let v = |x: usize, y: usize| a[y * w + x];
            ry[x] = if h < 2 {
                0.0
            } else if y == 0 {
                v(x, 1) - v(x, 0)
            } else if y == h - 1 {
                v(x, h - 1) - v(x, h - 2)
            } else {
                (v(x, y + 1) - v(x, y - 1)) * 0.5
            };
            rx[x] = if w < 2 {
                0.0
            } else if x == 0 {
                v(1, y) - v(0, y)
            } else if x == w - 1 {
                v(w - 1, y) - v(w - 2, y)
            } else {
                (v(x + 1, y) - v(x - 1, y)) * 0.5
            };
        }
    });
    (gy, gx)
}

// ---------------------------------------------------------------- renderer

#[derive(Clone)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    /// RGB8, row-major
    pub rgb: Vec<u8>,
}

struct Blob {
    cx: f32,
    cy: f32,
    r: f32,
    ang: f32,
    stretch: f32,
    harm: [(f32, f32); 4],
}

impl Blob {
    fn new(cx: f32, cy: f32, r: f32, rng: &mut Rng) -> Blob {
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
    fn mask(&self, x: f32, y: f32) -> f32 {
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
    fn extent(&self) -> f32 {
        self.r * (1.0 + self.harm.iter().map(|h| h.0).sum::<f32>()) * self.stretch.max(1.0) + 1.0
    }
}

/// Render one wallpaper (sharp) at w×h.
pub fn render(seed: u64, w: usize, h: usize) -> (Image, Palette) {
    let mut rng = Rng::new(seed);
    let pal = palette(&mut rng);
    let cols = pal.shapes();
    let scale = w as f32 / 1280.0;
    let mut canvas: Vec<Rgb> = vec![[pal.bg[0] * 1.1, pal.bg[1] * 1.1, pal.bg[2] * 1.1]; w * h];
    let (wf, hf) = (w as f32, h as f32);

    // big soft colour fields
    for _ in 0..7 {
        let (cx, cy, r) = (
            rng.uniform(-0.1, 1.1) * wf,
            rng.uniform(-0.1, 1.1) * hf,
            rng.uniform(260.0, 480.0) * scale,
        );
        let col = cols[rng.below(cols.len())];
        canvas.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, p) in row.iter_mut().enumerate() {
                let m = (1.0 - (x as f32 - cx).hypot(y as f32 - cy) / r).clamp(0.0, 1.0).powf(1.3);
                if m > 0.0 {
                    for c in 0..3 {
                        p[c] = p[c] * (1.0 - m) + col[c] * m;
                    }
                }
            }
        });
    }

    // glass panes: up to 7, not overlapping much, biggest first
    let mut spots: Vec<(f32, f32, f32)> = Vec::new();
    for _ in 0..400 {
        let r = rng.uniform(95.0, 230.0) * scale;
        let (cx, cy) = (rng.f() * wf, rng.f() * hf);
        if spots.iter().all(|&(r2, x, y)| (cx - x).hypot(cy - y) > (r + r2) * 0.7) {
            spots.push((r, cx, cy));
        }
        if spots.len() >= 7 {
            break;
        }
    }
    spots.sort_by(|a, b| b.0.total_cmp(&a.0));
    let light = {
        let n = 0.5f32.hypot(0.7);
        [-0.5 / n, -0.7 / n]
    };
    let hv = {
        let n = (0.35f32 * 0.35 + 0.25 + 1.0).sqrt();
        [-0.35 / n, -0.5 / n, 1.0 / n]
    };
    for (r, cx, cy) in spots {
        let blob = Blob::new(cx, cy, r, &mut rng);
        // everything below happens in the blob's box (plus room for shadow and blur)
        let ext = blob.extent() + 100.0 * scale;
        let (x0, x1) =
            (((cx - ext).floor().max(0.0)) as usize, ((cx + ext).ceil().min(wf)) as usize);
        let (y0, y1) =
            (((cy - ext).floor().max(0.0)) as usize, ((cy + ext).ceil().min(hf)) as usize);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let (bw, bh) = (x1 - x0, y1 - y0);
        let mut m = vec![0.0f32; bw * bh];
        m.par_chunks_mut(bw).enumerate().for_each(|(j, row)| {
            for (i, v) in row.iter_mut().enumerate() {
                *v = blob.mask((x0 + i) as f32, (y0 + j) as f32);
            }
        });
        if !m.iter().any(|v| *v > 0.0) {
            continue;
        }
        let tint = cols[rng.below(cols.len())];
        let tint2 = cols[rng.below(cols.len())];

        // soft shadow, offset down-right
        let (sx, sy) = ((12.0 * scale) as isize, (22.0 * scale) as isize);
        let mut shadow = vec![0.0f32; bw * bh];
        for j in 0..bh as isize {
            for i in 0..bw as isize {
                let (si, sj) = (i - sx, j - sy);
                if si >= 0 && sj >= 0 {
                    shadow[(j * bw as isize + i) as usize] = m[(sj * bw as isize + si) as usize];
                }
            }
        }
        gauss(&mut shadow, bw, bh, 20.0 * scale);
        canvas.par_chunks_mut(w).skip(y0).take(bh).enumerate().for_each(|(j, row)| {
            for i in 0..bw {
                let s = shadow[j * bw + i] * 0.38;
                for c in &mut row[x0 + i] {
                    *c *= 1.0 - s;
                }
            }
        });

        // lens-like height and the refraction it causes
        let mut dome = m.clone();
        gauss(&mut dome, bw, bh, 16.0 * scale);
        let (gy, gx) = gradient(&dome, bw, bh);
        let dome_max = dome.iter().copied().fold(1e-3f32, f32::max);
        let k = 1100.0 * scale;
        let mut refr: Vec<Rgb> = vec![[0.0; 3]; bw * bh];
        refr.par_chunks_mut(bw).enumerate().for_each(|(j, row)| {
            for (i, p) in row.iter_mut().enumerate() {
                let n = j * bw + i;
                let xi = ((x0 + i) as f32 + gx[n] * k).clamp(0.0, wf - 1.0) as usize;
                let yi = ((y0 + j) as f32 + gy[n] * k).clamp(0.0, hf - 1.0) as usize;
                *p = canvas[yi * w + xi];
            }
        });
        let mut frost: [Vec<f32>; 3] = std::array::from_fn(|c| refr.iter().map(|p| p[c]).collect());
        for f in &mut frost {
            gauss(f, bw, bh, 5.0 * scale);
        }

        // rim: bright where the edge faces the light, a dimmer echo opposite
        let mut mg = m.clone();
        gauss(&mut mg, bw, bh, 1.6);
        let (egy, egx) = gradient(&mg, bw, bh);

        canvas.par_chunks_mut(w).skip(y0).take(bh).enumerate().for_each(|(j, row)| {
            for i in 0..bw {
                let n = j * bw + i;
                let mv = m[n];
                if mv <= 0.0 {
                    continue;
                }
                let (x, y) = ((x0 + i) as f32, (y0 + j) as f32);
                let tt = (((x - cx) * 0.6 + (y - cy) * 0.8) / (2.0 * r) + 0.5).clamp(0.0, 1.0);
                let sheen = (1.0 - (dome[n] / dome_max).clamp(0.0, 1.0)).powf(2.2);
                let gl = egx[n].hypot(egy[n]);
                let mag = (gl * 3.2).clamp(0.0, 1.0);
                let face = -egx[n] / (gl + 1e-6) * light[0] + -egy[n] / (gl + 1e-6) * light[1];
                let rim = mag
                    * (0.18
                        + 0.82 * face.clamp(0.0, 1.0).powf(1.4)
                        + 0.45 * (-face).clamp(0.0, 1.0).powi(2));
                let (nx, ny, nz) = (-gx[n] * 14.0, -gy[n] * 14.0, 1.0f32);
                let nl = (nx * nx + ny * ny + nz * nz).sqrt();
                let spec =
                    ((nx * hv[0] + ny * hv[1] + nz * hv[2]) / nl).clamp(0.0, 1.0).powi(70) * 0.55;
                let p = &mut row[x0 + i];
                for c in 0..3 {
                    let pane = tint[c] * (1.0 - tt) + tint2[c] * tt;
                    let mut body = frost[c][n] * (0.20 + 0.95 * pane) * 0.66
                        + refr[n][c] * 0.06
                        + pane * 0.46
                        + 0.04;
                    body += (0.10 + pane * 0.06) * sheen;
                    let lit = (body + rim * 0.95 + spec).clamp(0.0, 1.0);
                    p[c] = p[c] * (1.0 - mv) + lit * mv;
                }
            }
        });
    }

    // vignette + a little grain against banding
    let nseed = rng.next_u64();
    let mut rgb = vec![0u8; w * h * 3];
    rgb.par_chunks_mut(w * 3).enumerate().for_each(|(y, out)| {
        for x in 0..w {
            let d = ((x as f32 - wf * 0.5) / wf).hypot((y as f32 - hf * 0.5) / hf);
            let g = 1.08 - 0.38 * d;
            let n = hash_noise(nseed, x as u32, y as u32) * 0.005;
            let p = canvas[y * w + x];
            for c in 0..3 {
                out[x * 3 + c] = ((p[c] * g + n).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    });
    (Image { w, h, rgb }, pal)
}

/// Blurred twin for glass surfaces: half size, gaussian `sigma` in full-size pixels.
pub fn blurred(img: &Image, sigma: f32) -> Image {
    let (w, h) = (img.w / 2, img.h / 2);
    let mut planes: [Vec<f32>; 3] = std::array::from_fn(|_| vec![0.0; w * h]);
    for (c, p) in planes.iter_mut().enumerate() {
        p.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let at = |dx: usize, dy: usize| {
                    img.rgb[((2 * y + dy) * img.w + 2 * x + dx) * 3 + c] as f32
                };
                *v = (at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) * 0.25;
            }
        });
        gauss(p, w, h, sigma / 2.0);
    }
    let mut rgb = vec![0u8; w * h * 3];
    rgb.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
        for c in 0..3 {
            px[c] = (planes[c][i] + 0.5).clamp(0.0, 255.0) as u8;
        }
    });
    Image { w, h, rgb }
}
