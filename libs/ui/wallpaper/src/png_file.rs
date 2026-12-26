//! Reading and writing wallpapers as PNG files.
use crate::Image;
use std::path::Path;

pub fn write_png(img: &Image, path: &Path) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
    let mut e = png::Encoder::new(f, img.w as u32, img.h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.set_adaptive_filter(png::AdaptiveFilterType::NonAdaptive);
    e.set_filter(png::FilterType::Sub);
    let mut wr = e.write_header().map_err(std::io::Error::other)?;
    wr.write_image_data(&img.rgb).map_err(std::io::Error::other)?;
    wr.finish().map_err(std::io::Error::other)?;
    std::fs::rename(&tmp, path)
}

/// Read a PNG written by `write_png` (or any 8-bit RGB/RGBA PNG) as RGB8.
pub fn read_png(path: &Path) -> std::io::Result<Image> {
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = dec.read_info().map_err(std::io::Error::other)?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(std::io::Error::other)?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgb = match info.color_type {
        png::ColorType::Rgb => {
            buf.truncate(w * h * 3);
            buf
        }
        png::ColorType::Rgba => {
            buf.chunks_exact(4).take(w * h).flat_map(|p| [p[0], p[1], p[2]]).collect()
        }
        png::ColorType::Grayscale => buf.iter().take(w * h).flat_map(|v| [*v, *v, *v]).collect(),
        png::ColorType::GrayscaleAlpha => {
            buf.chunks_exact(2).take(w * h).flat_map(|p| [p[0], p[0], p[0]]).collect()
        }
        png::ColorType::Indexed => return Err(std::io::Error::other("indexed PNG not expanded")),
    };
    Ok(Image { w, h, rgb })
}
