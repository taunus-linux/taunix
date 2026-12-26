//! How much a wallpaper has to be darkened for the white text on the home screen.
use crate::{contrast, Image};

/// What every wallpaper gets.
pub const TEXT_DIM: f32 = 0.22;
/// Enough for white text on plain white.
const MOST: f32 = 0.6;
const READABLE: f32 = 4.5;

/// The black to put over `img` (0..1) so that white text is readable (4.5:1) on all but the
/// brightest 2 % of it. Pass the blurred wallpaper: it is what lies behind a word on average.
pub fn text_dim(img: &Image) -> f32 {
    let samples: Vec<[f32; 3]> = img
        .rgb
        .chunks_exact(3)
        .step_by(61)
        .map(|p| [p[0], p[1], p[2]].map(|v| v as f32 / 255.0))
        .collect();
    let readable = |dim: f32| {
        let ok = samples
            .iter()
            .filter(|c| contrast([1.0; 3], c.map(|v| v * (1.0 - dim))) >= READABLE)
            .count();
        ok * 100 >= samples.len() * 98
    };
    let mut dim = TEXT_DIM;
    while dim < MOST && !readable(dim) {
        dim += 0.02;
    }
    dim.min(MOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(v: u8) -> Image {
        Image { w: 100, h: 100, rgb: vec![v; 30_000] }
    }

    #[test]
    fn dark_wallpapers_stay_as_they_are() {
        assert_eq!(text_dim(&plain(40)), TEXT_DIM);
    }

    #[test]
    fn white_text_is_readable_on_a_white_wallpaper() {
        let dim = text_dim(&plain(255));
        assert!(contrast([1.0; 3], [1.0 - dim; 3]) >= READABLE, "{dim}");
    }

    #[test]
    fn a_bright_corner_counts() {
        let mut img = plain(20);
        img.rgb[..6_000].fill(255);
        assert!(text_dim(&img) > 0.4);
    }
}
