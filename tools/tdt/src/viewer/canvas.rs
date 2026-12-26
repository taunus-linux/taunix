//! Drawing the device image into the window, and mapping window positions back to the screen.

/// A decoded screen image, one `0x00RRGGBB` word per pixel.
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The largest rectangle with the image's aspect ratio that fits the window, centred.
pub fn fit(win_w: f64, win_h: f64, img_w: f64, img_h: f64) -> Rect {
    let scale = (win_w / img_w).min(win_h / img_h);
    let (w, h) = (img_w * scale, img_h * scale);
    Rect { x: (win_w - w) / 2.0, y: (win_h - h) / 2.0, w, h }
}

impl Rect {
    /// Window position -> fractions of the screen; None outside the image.
    pub fn to_fraction(&self, px: f64, py: f64) -> Option<(f64, f64)> {
        let (fx, fy) = ((px - self.x) / self.w, (py - self.y) / self.h);
        ((0.0..=1.0).contains(&fx) && (0.0..=1.0).contains(&fy)).then_some((fx, fy))
    }
}

/// Nearest-neighbour scale into `buf` (win_w x win_h); the bars around the image are black.
pub fn draw(buf: &mut [u32], win_w: usize, win_h: usize, img: &Image) {
    buf.fill(0);
    if img.width == 0 || img.height == 0 || win_w == 0 || win_h == 0 {
        return;
    }
    let r = fit(win_w as f64, win_h as f64, img.width as f64, img.height as f64);
    let (x0, y0) = (r.x.round() as usize, r.y.round() as usize);
    let (w, h) = (
        (r.w.round() as usize).min(win_w - x0.min(win_w)),
        (r.h.round() as usize).min(win_h - y0.min(win_h)),
    );
    // source column per destination column, computed once
    let cols: Vec<usize> = (0..w)
        .map(|x| (x * img.width / r.w.round().max(1.0) as usize).min(img.width - 1))
        .collect();
    for y in 0..h {
        let sy = (y * img.height / r.h.round().max(1.0) as usize).min(img.height - 1);
        let src = &img.pixels[sy * img.width..(sy + 1) * img.width];
        let dst = &mut buf[(y0 + y) * win_w + x0..(y0 + y) * win_w + x0 + w];
        for (d, &sx) in dst.iter_mut().zip(&cols) {
            *d = src[sx];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_letterboxes() {
        let r = fit(1000.0, 1000.0, 1280.0, 800.0);
        assert_eq!((r.x, r.w, r.h), (0.0, 1000.0, 625.0));
        assert_eq!(r.y, 187.5);
    }

    #[test]
    fn fractions_and_bars() {
        let r = fit(1000.0, 1000.0, 1280.0, 800.0);
        assert_eq!(r.to_fraction(500.0, 500.0), Some((0.5, 0.5)));
        assert_eq!(r.to_fraction(500.0, 100.0), None); // black bar
    }

    #[test]
    fn draw_fills_window() {
        let img = Image { width: 2, height: 1, pixels: vec![1, 2] };
        let mut buf = vec![9; 4 * 2];
        draw(&mut buf, 4, 2, &img);
        assert_eq!(buf, vec![1, 1, 2, 2, 1, 1, 2, 2]);
    }
}
