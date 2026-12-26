//! files.thumb: a small JPEG of a picture.
use base64::Engine;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use std::sync::Mutex;
use taunus_companion_proto::api::{Thumb, ThumbRequest, MAX_THUMB};
use taunus_companion_proto::Error;
use taunus_fs::Root;

/// Larger files and pictures are not opened.
const MAX_FILE: u64 = 40 << 20;
const MAX_EDGE: u32 = 12_000;
const MAX_MEMORY: u64 = 256 << 20;

/// One at a time: decoding a photo takes memory.
static BUSY: Mutex<()> = Mutex::new(());

pub fn make(root: &Root, r: ThumbRequest) -> Result<Thumb, Error> {
    let path = crate::files::readable(root, &r.path)?;
    let meta = path.metadata().map_err(|e| Error::failed(e.to_string()))?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(Error::unsupported("no preview of this"));
    }
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let no = |_| Error::unsupported("no preview of this");
    let mut reader = ImageReader::open(&path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|e| Error::failed(e.to_string()))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(no)?;
    // photos from phones are stored sideways and say so
    let turn = decoder.orientation().map_err(no)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(no)?;
    picture.apply_orientation(turn);
    let edge = r.size.clamp(16, MAX_THUMB);
    let small = picture.thumbnail(edge, edge).to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 75)
        .encode_image(&small)
        .map_err(no)?;
    Ok(Thumb {
        mime: "image/jpeg".into(),
        data: base64::engine::general_purpose::STANDARD.encode(jpeg),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_and_short_enough() {
        let d = tempfile::tempdir().unwrap();
        // noise compresses worst: the answer still fits a protocol line
        let img = image::RgbImage::from_fn(900, 700, |x, y| {
            let n = x.wrapping_mul(2_654_435_761).wrapping_add(y.wrapping_mul(40_503)) >> 7;
            image::Rgb([n as u8, (n >> 8) as u8, (n >> 16) as u8])
        });
        img.save(d.path().join("a.png")).unwrap();
        std::fs::write(d.path().join("b.png"), "not a picture").unwrap();
        let root = Root::new(d.path()).unwrap();
        let t = make(&root, ThumbRequest { path: "a.png".into(), size: 4000 }).unwrap();
        assert!(t.data.len() < 60 * 1024, "{}", t.data.len());
        let back = image::load_from_memory(
            &base64::engine::general_purpose::STANDARD.decode(&t.data).unwrap(),
        )
        .unwrap();
        assert_eq!((back.width(), back.height()), (256, 199));
        assert!(make(&root, ThumbRequest { path: "b.png".into(), size: 64 }).is_err());
    }
}
