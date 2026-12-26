//! Operations on w×h float planes: blur and gradient.
use crate::par::*;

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
        for (x, v) in d.iter_mut().enumerate() {
            *v = acc * inv;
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
pub(crate) fn gradient(a: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_flat_planes_and_mass() {
        let (w, h) = (50, 40);
        let mut a = vec![0.7f32; w * h];
        gauss(&mut a, w, h, 6.0);
        assert!(a.iter().all(|v| (v - 0.7).abs() < 1e-5));
        let mut d = vec![0.0f32; w * h];
        d[20 * w + 25] = 1.0;
        gauss(&mut d, w, h, 3.0);
        let s: f32 = d.iter().sum();
        assert!((s - 1.0).abs() < 1e-3, "{s}");
        assert!(d[20 * w + 25] > d[20 * w + 30] && d[20 * w + 30] > 0.0);
    }
}
