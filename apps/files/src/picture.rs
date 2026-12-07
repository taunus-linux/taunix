//! A picture file as pixels no larger than the screen, turned the way the camera held it.
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use std::path::Path;
use taunus_app::{Rgba8Pixel, SharedPixelBuffer};

/// What is shown is never larger than this.
const FIT: (u32, u32) = (1280, 800);
/// Memory a picture may take while it is read (a 60 megapixel photo fits).
const MAX_ALLOC: u64 = 256 * 1024 * 1024;

pub fn load(path: &Path) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let read = || -> image::ImageResult<DynamicImage> {
        let mut reader = ImageReader::open(path)?.with_guessed_format()?;
        let mut limits = Limits::default();
        limits.max_alloc = Some(MAX_ALLOC);
        reader.limits(limits);
        let mut decoder = reader.into_decoder()?;
        let turn = decoder.orientation()?;
        let mut picture = DynamicImage::from_decoder(decoder)?;
        picture.apply_orientation(turn);
        Ok(picture)
    };
    let mut picture = read().map_err(|e| e.to_string())?;
    if picture.width() > FIT.0 || picture.height() > FIT.1 {
        picture = picture.thumbnail(FIT.0, FIT.1);
    }
    let rgba = picture.into_rgba8();
    Ok(SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn large_pictures_are_made_smaller() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("big.png");
        image::RgbImage::new(3000, 1000).save(&file).unwrap();
        let p = super::load(&file).unwrap();
        assert_eq!((p.width(), p.height()), (1280, 427));
        std::fs::write(&file, "no picture").unwrap();
        assert!(super::load(&file).is_err());
    }
}
