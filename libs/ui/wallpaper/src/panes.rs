//! The frosted glass panes: where they sit, and each one's shadow, refraction, frost and rim light.
use crate::blob::Blob;
use crate::colour::Rgb;
use crate::par::*;
use crate::planes::{gauss, gradient};
use crate::render::Canvas;
use crate::rng::Rng;

/// The part of the canvas a pane can touch: its box plus room for shadow and blur.
struct Area {
    x0: usize,
    y0: usize,
    bw: usize,
    bh: usize,
}

impl Area {
    fn around(blob: &Blob, cx: f32, cy: f32, canvas: &Canvas) -> Option<Area> {
        let (wf, hf) = (canvas.w as f32, canvas.h as f32);
        let ext = blob.extent() + 100.0 * canvas.scale;
        let (x0, x1) =
            (((cx - ext).floor().max(0.0)) as usize, ((cx + ext).ceil().min(wf)) as usize);
        let (y0, y1) =
            (((cy - ext).floor().max(0.0)) as usize, ((cy + ext).ceil().min(hf)) as usize);
        (x1 > x0 && y1 > y0).then(|| Area { x0, y0, bw: x1 - x0, bh: y1 - y0 })
    }
}

/// Up to 7 panes as (radius, x, y), not overlapping much, biggest first.
pub(crate) fn place_panes(w: usize, h: usize, scale: f32, rng: &mut Rng) -> Vec<(f32, f32, f32)> {
    let (wf, hf) = (w as f32, h as f32);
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
    spots
}

/// Draw one pane of `spot` (radius, x, y) over what the canvas holds already.
pub(crate) fn draw_pane(canvas: &mut Canvas, spot: (f32, f32, f32), cols: &[Rgb], rng: &mut Rng) {
    let (r, cx, cy) = spot;
    let scale = canvas.scale;
    let blob = Blob::new(cx, cy, r, rng);
    let Some(area) = Area::around(&blob, cx, cy, canvas) else {
        return;
    };
    let Area { x0, y0, bw, bh } = area;
    let mut m = vec![0.0f32; bw * bh];
    m.par_chunks_mut(bw).enumerate().for_each(|(j, row)| {
        for (i, v) in row.iter_mut().enumerate() {
            *v = blob.mask((x0 + i) as f32, (y0 + j) as f32);
        }
    });
    if !m.iter().any(|v| *v > 0.0) {
        return;
    }
    let tint = cols[rng.below(cols.len())];
    let tint2 = cols[rng.below(cols.len())];
    cast_shadow(canvas, &area, &m);

    // lens-like height and the refraction it causes
    let mut dome = m.clone();
    gauss(&mut dome, bw, bh, 16.0 * scale);
    let (gy, gx) = gradient(&dome, bw, bh);
    let dome_max = dome.iter().copied().fold(1e-3f32, f32::max);
    let refr = refract(canvas, &area, &gy, &gx);
    let mut frost: [Vec<f32>; 3] = std::array::from_fn(|c| refr.iter().map(|p| p[c]).collect());
    for f in &mut frost {
        gauss(f, bw, bh, 5.0 * scale);
    }

    // rim: bright where the edge faces the light, a dimmer echo opposite
    let mut mg = m.clone();
    gauss(&mut mg, bw, bh, 1.6);
    let (egy, egx) = gradient(&mg, bw, bh);

    let glass = Glass { m, dome, dome_max, gy, gx, refr, frost, egy, egx, tint, tint2 };
    glass.paint(canvas, &area, spot);
}

/// Soft shadow of the mask `m`, offset down-right.
fn cast_shadow(canvas: &mut Canvas, area: &Area, m: &[f32]) {
    let Area { x0, y0, bw, bh } = *area;
    let scale = canvas.scale;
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
    canvas.px.par_chunks_mut(canvas.w).skip(y0).take(bh).enumerate().for_each(|(j, row)| {
        for i in 0..bw {
            let s = shadow[j * bw + i] * 0.38;
            for c in &mut row[x0 + i] {
                *c *= 1.0 - s;
            }
        }
    });
}

/// The canvas as seen through a lens with the height gradient (gy, gx).
fn refract(canvas: &Canvas, area: &Area, gy: &[f32], gx: &[f32]) -> Vec<Rgb> {
    let Area { x0, y0, bw, bh } = *area;
    let w = canvas.w;
    let (wf, hf) = (w as f32, canvas.h as f32);
    let k = 1100.0 * canvas.scale;
    let mut refr: Vec<Rgb> = vec![[0.0; 3]; bw * bh];
    refr.par_chunks_mut(bw).enumerate().for_each(|(j, row)| {
        for (i, p) in row.iter_mut().enumerate() {
            let n = j * bw + i;
            let xi = ((x0 + i) as f32 + gx[n] * k).clamp(0.0, wf - 1.0) as usize;
            let yi = ((y0 + j) as f32 + gy[n] * k).clamp(0.0, hf - 1.0) as usize;
            *p = canvas.px[yi * w + xi];
        }
    });
    refr
}

/// The planes (one value per pixel of the pane's area) and tints a pane is shaded from.
struct Glass {
    m: Vec<f32>,
    dome: Vec<f32>,
    dome_max: f32,
    gy: Vec<f32>,
    gx: Vec<f32>,
    refr: Vec<Rgb>,
    frost: [Vec<f32>; 3],
    egy: Vec<f32>,
    egx: Vec<f32>,
    tint: Rgb,
    tint2: Rgb,
}

impl Glass {
    fn paint(&self, canvas: &mut Canvas, area: &Area, spot: (f32, f32, f32)) {
        let Area { x0, y0, bw, bh } = *area;
        let (r, cx, cy) = spot;
        let light = {
            let n = 0.5f32.hypot(0.7);
            [-0.5 / n, -0.7 / n]
        };
        let hv = {
            let n = (0.35f32 * 0.35 + 0.25 + 1.0).sqrt();
            [-0.35 / n, -0.5 / n, 1.0 / n]
        };
        canvas.px.par_chunks_mut(canvas.w).skip(y0).take(bh).enumerate().for_each(|(j, row)| {
            for i in 0..bw {
                let n = j * bw + i;
                let mv = self.m[n];
                if mv <= 0.0 {
                    continue;
                }
                let (x, y) = ((x0 + i) as f32, (y0 + j) as f32);
                let tt = (((x - cx) * 0.6 + (y - cy) * 0.8) / (2.0 * r) + 0.5).clamp(0.0, 1.0);
                let sheen = (1.0 - (self.dome[n] / self.dome_max).clamp(0.0, 1.0)).powf(2.2);
                let rim = self.rim(n, light);
                let spec = self.specular(n, hv);
                let p = &mut row[x0 + i];
                for (c, v) in p.iter_mut().enumerate() {
                    let pane = self.tint[c] * (1.0 - tt) + self.tint2[c] * tt;
                    let mut body = self.frost[c][n] * (0.20 + 0.95 * pane) * 0.66
                        + self.refr[n][c] * 0.06
                        + pane * 0.46
                        + 0.04;
                    body += (0.10 + pane * 0.06) * sheen;
                    let lit = (body + rim * 0.95 + spec).clamp(0.0, 1.0);
                    *v = *v * (1.0 - mv) + lit * mv;
                }
            }
        });
    }

    fn rim(&self, n: usize, light: [f32; 2]) -> f32 {
        let (egx, egy) = (self.egx[n], self.egy[n]);
        let gl = egx.hypot(egy);
        let mag = (gl * 3.2).clamp(0.0, 1.0);
        let face = -egx / (gl + 1e-6) * light[0] + -egy / (gl + 1e-6) * light[1];
        mag * (0.18
            + 0.82 * face.clamp(0.0, 1.0).powf(1.4)
            + 0.45 * (-face).clamp(0.0, 1.0).powi(2))
    }

    fn specular(&self, n: usize, hv: [f32; 3]) -> f32 {
        let (nx, ny, nz) = (-self.gx[n] * 14.0, -self.gy[n] * 14.0, 1.0f32);
        let nl = (nx * nx + ny * ny + nz * nz).sqrt();
        ((nx * hv[0] + ny * hv[1] + nz * hv[2]) / nl).clamp(0.0, 1.0).powi(70) * 0.55
    }
}
