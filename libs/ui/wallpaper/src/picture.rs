//! A picture as wallpaper: decoded, turned the way the camera held it, cut to the screen, dimmed
//! if so bright that white text would get lost; and the hue the system's colours take from it.
use crate::Image;
use image::{DynamicImage, ImageDecoder};
use std::path::Path;

/// The mean brightness (0..1) a wallpaper may have under white text.
const BRIGHTEST: f32 = 0.55;
/// Pictures without colour take this hue (azure).
const GREY_HUE: f32 = 0.58;

/// `path` filling w×h (centre cut).
pub fn load_picture(path: &Path, w: usize, h: usize) -> std::io::Result<Image> {
    let err = std::io::Error::other;
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(err)?;
    let orientation = decoder.orientation().map_err(err)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(err)?;
    img.apply_orientation(orientation);
    let mut rgb = img
        .resize_to_fill(w as u32, h as u32, image::imageops::FilterType::Triangle)
        .into_rgb8()
        .into_raw();
    dim(&mut rgb);
    Ok(Image { w, h, rgb })
}

fn dim(rgb: &mut [u8]) {
    let sum: u64 = rgb
        .chunks_exact(3)
        .map(|p| (54 * p[0] as u64 + 183 * p[1] as u64 + 19 * p[2] as u64) >> 8)
        .sum();
    let mean = sum as f32 / (rgb.len() / 3).max(1) as f32 / 255.0;
    if mean > BRIGHTEST {
        let f = BRIGHTEST / mean;
        rgb.iter_mut().for_each(|v| *v = (*v as f32 * f) as u8);
    }
}

/// The size of [`thumbnail`]s.
pub const THUMB: (usize, usize) = (240, 150);

/// A small copy of the picture for choosing it, kept for next time.
pub fn thumbnail(path: &Path) -> std::io::Result<Image> {
    let dir = taunus_core::paths::cache_dir().join("wallpaper-thumbs");
    let file = dir.join(format!("{}.png", crate::picture_id(path)));
    if let Ok(img) = crate::read_png(&file) {
        return Ok(img);
    }
    let img = load_picture(path, THUMB.0, THUMB.1)?;
    // the thumbnail is good even if it cannot be kept
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| crate::write_png(&img, &file)) {
        eprintln!("wallpaper: thumbnail {}: {e}", file.display());
    }
    Ok(img)
}

/// The hue (0..1) most of the colour in the picture has.
pub fn dominant_hue(img: &Image) -> f32 {
    const BINS: usize = 36;
    let mut bins = [0.0f32; BINS];
    for p in img.rgb.chunks_exact(3).step_by(17) {
        let [r, g, b] = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        if d < 0.08 {
            continue;
        }
        let h = if max == r {
            (g - b) / d
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        // chroma: saturation times brightness
        bins[((h / 6.0).rem_euclid(1.0) * BINS as f32) as usize % BINS] += d;
    }
    // neighbours count along, so a colour split over two bins still wins
    let score = |i: usize| bins[i] + 0.5 * (bins[(i + 1) % BINS] + bins[(i + BINS - 1) % BINS]);
    let best = (0..BINS).max_by(|&a, &b| score(a).total_cmp(&score(b))).unwrap_or(0);
    let total: f32 = bins.iter().sum();
    if total < 0.005 * (img.rgb.len() / 3 / 17) as f32 {
        return GREY_HUE;
    }
    (best as f32 + 0.5) / BINS as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_to_screen_dimmed_and_hued() {
        let path =
            std::env::temp_dir().join(format!("taunus-wp-picture-{}.png", std::process::id()));
        crate::write_png(&Image { w: 30, h: 60, rgb: [250, 240, 200].repeat(1800) }, &path)
            .unwrap();
        let img = load_picture(&path, 128, 80).unwrap();
        assert_eq!((img.w, img.h, img.rgb.len()), (128, 80, 128 * 80 * 3));
        assert!(img.rgb[1] < 160, "not dimmed: {}", img.rgb[1]);
        let flat = |c: [u8; 3]| dominant_hue(&Image { w: 100, h: 100, rgb: c.repeat(10_000) });
        assert!(flat([200, 20, 20]) < 0.05);
        assert!((flat([20, 200, 20]) - 0.33).abs() < 0.05);
        assert_eq!(flat([90, 90, 90]), GREY_HUE);
        assert!(load_picture(Path::new("/nonexistent.png"), 10, 10).is_err());
        let _ = std::fs::remove_file(path);
    }
}
