//! The renderer: the seeded glass wallpaper and its blurred twin.
//! Pure computation (no files, no settings), so it also builds for the web page
//! (tools/wallpaper-web).
use crate::colour::{palette, Palette, Rgb};
use crate::panes::{draw_pane, place_panes};
use crate::par::*;
use crate::planes::gauss;
use crate::rng::{hash_noise, Rng};

#[derive(Clone)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    /// RGB8, row-major
    pub rgb: Vec<u8>,
}

/// What is painted on: a w×h float picture and the scale of its shapes (1.0 at 1280 wide).
pub(crate) struct Canvas {
    pub w: usize,
    pub h: usize,
    pub scale: f32,
    pub px: Vec<Rgb>,
}

/// Render one wallpaper (sharp) at w×h.
pub fn render(seed: u64, w: usize, h: usize) -> (Image, Palette) {
    let mut rng = Rng::new(seed);
    let pal = palette(&mut rng);
    let cols = pal.shapes();
    let scale = w as f32 / 1280.0;
    let base = [pal.bg[0] * 1.1, pal.bg[1] * 1.1, pal.bg[2] * 1.1];
    let mut canvas = Canvas { w, h, scale, px: vec![base; w * h] };
    draw_fields(&mut canvas, &cols, &mut rng);
    for (r, cx, cy) in place_panes(w, h, scale, &mut rng) {
        draw_pane(&mut canvas, (r, cx, cy), &cols, &mut rng);
    }
    let rgb = finish(&canvas, rng.next_u64());
    (Image { w, h, rgb }, pal)
}

/// Big soft colour fields.
fn draw_fields(canvas: &mut Canvas, cols: &[Rgb], rng: &mut Rng) {
    let (w, scale) = (canvas.w, canvas.scale);
    let (wf, hf) = (w as f32, canvas.h as f32);
    for _ in 0..7 {
        let (cx, cy, r) = (
            rng.uniform(-0.1, 1.1) * wf,
            rng.uniform(-0.1, 1.1) * hf,
            rng.uniform(260.0, 480.0) * scale,
        );
        let col = cols[rng.below(cols.len())];
        canvas.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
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
}

/// Vignette and a little grain against banding, down to RGB8.
fn finish(canvas: &Canvas, nseed: u64) -> Vec<u8> {
    let w = canvas.w;
    let (wf, hf) = (w as f32, canvas.h as f32);
    let mut rgb = vec![0u8; w * canvas.h * 3];
    rgb.par_chunks_mut(w * 3).enumerate().for_each(|(y, out)| {
        for x in 0..w {
            let d = ((x as f32 - wf * 0.5) / wf).hypot((y as f32 - hf * 0.5) / hf);
            let g = 1.08 - 0.38 * d;
            let n = hash_noise(nseed, x as u32, y as u32) * 0.005;
            let p = canvas.px[y * w + x];
            for c in 0..3 {
                out[x * 3 + c] = ((p[c] * g + n).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    });
    rgb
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_per_seed() {
        let (a, pa) = render(7, 160, 100);
        let (b, pb) = render(7, 160, 100);
        let (c, _) = render(8, 160, 100);
        assert!(a.rgb == b.rgb && pa == pb);
        assert!(a.rgb != c.rgb);
    }
}
