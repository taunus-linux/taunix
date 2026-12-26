//! A tile's PNG to RGBA pixels.
use crate::mercator::TILE;
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// Fails on a broken PNG, or one larger than a tile (the bytes come from the network: its header
/// must not decide how much is allocated).
pub fn decode(bytes: &[u8]) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let mut d = png::Decoder::new(bytes);
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let (w, h) = (r.info().width, r.info().height);
    if w > TILE || h > TILE {
        return Err("unexpected image size".into());
    }
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width, info.height);
    let mut px = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let out = px.make_mut_bytes();
    let src = &buf[..info.buffer_size()];
    let n = (w * h) as usize;
    match info.color_type {
        png::ColorType::Rgba => out.copy_from_slice(src),
        png::ColorType::Rgb => (0..n).for_each(|i| {
            out[i * 4..i * 4 + 3].copy_from_slice(&src[i * 3..i * 3 + 3]);
            out[i * 4 + 3] = 255;
        }),
        png::ColorType::GrayscaleAlpha => (0..n).for_each(|i| {
            out[i * 4..i * 4 + 3].fill(src[i * 2]);
            out[i * 4 + 3] = src[i * 2 + 1];
        }),
        png::ColorType::Grayscale => (0..n).for_each(|i| {
            out[i * 4..i * 4 + 3].fill(src[i]);
            out[i * 4 + 3] = 255;
        }),
        png::ColorType::Indexed => return Err("unexpected palette image".into()),
    }
    Ok(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_png(w: u32, pixels: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        let mut e = png::Encoder::new(&mut b, w, 1);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(pixels).unwrap();
        b
    }

    #[test]
    fn decodes_png() {
        let px = decode(&rgb_png(2, &[255, 0, 0, 0, 0, 255])).unwrap();
        assert_eq!(px.as_bytes(), &[255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn rejects_images_larger_than_a_tile() {
        let w = TILE + 1;
        assert!(decode(&rgb_png(w, &vec![0; w as usize * 3])).is_err());
    }
}
