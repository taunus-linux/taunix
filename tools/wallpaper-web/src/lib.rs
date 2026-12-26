//! `taunus_wallpaper::render` for the website, without wasm-bindgen: the page calls
//! `render(seed, w, h)`, then reads w×h RGBA pixels at `pixels()` and the colour scheme (6 RGB
//! triples) at `colours()` from the module's memory.
use taunus_wallpaper::{render as draw, scheme, Palette};

/// More pixels would overflow the renderer's largest buffer (3 floats a pixel) on wasm32.
const MAX_PIXELS: u64 = i32::MAX as u64 / 12;

static mut PIXELS: Vec<u8> = Vec::new();
static mut COLOURS: [u8; 18] = [0; 18];

/// Renders the wallpaper of `seed` at w×h, exactly as the device does. Returns false, leaving the
/// last picture in place, for a size of 0 or one too large to address.
#[no_mangle]
pub extern "C" fn render(seed: u32, w: u32, h: u32) -> bool {
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return false;
    }
    let (img, pal) = draw(seed as u64, w as usize, h as usize);
    let cols = colour_bytes(&pal);
    let rgba = with_alpha(&img.rgb);
    // SAFETY: single-threaded module, nothing else touches these
    unsafe {
        PIXELS = rgba;
        COLOURS = cols;
    }
    true
}

/// The pixels of the last `render`; the pointer is stale after the next one.
#[no_mangle]
pub extern "C" fn pixels() -> *const u8 {
    // SAFETY: single-threaded module, `render` is not running
    unsafe { (*std::ptr::addr_of!(PIXELS)).as_ptr() }
}

/// accent, on_accent, background, surface, surface_high, wallpaper background
#[no_mangle]
pub extern "C" fn colours() -> *const u8 {
    std::ptr::addr_of!(COLOURS) as *const u8
}

/// The scheme of `pal` in the order of `colours()`.
fn colour_bytes(pal: &Palette) -> [u8; 18] {
    let s = scheme(pal);
    let all = [s.accent, s.on_accent, s.background, s.surface, s.surface_high, pal.bg];
    std::array::from_fn(|i| (all[i / 3][i % 3].clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// RGB8 to opaque RGBA8, as a canvas wants it.
fn with_alpha(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_oversized() {
        assert!(!render(1, 0, 10));
        assert!(!render(1, 10, 0));
        // w * h wraps to 0 in 32 bits
        assert!(!render(1, 1 << 16, 1 << 16));
        assert!(!render(1, u32::MAX, u32::MAX));
    }

    // the only test that renders: the statics are shared
    #[test]
    fn exports_the_devices_picture_and_colours() {
        let (w, h) = (64, 40);
        assert!(render(7, w, h));
        let (img, pal) = draw(7, w as usize, h as usize);
        // SAFETY: the pointers cover w×h×4 and 18 bytes, and no other test renders
        let (rgba, cols) = unsafe {
            (
                std::slice::from_raw_parts(pixels(), (w * h * 4) as usize),
                std::slice::from_raw_parts(colours(), 18),
            )
        };
        assert_eq!(rgba, with_alpha(&img.rgb));
        assert_eq!(cols, colour_bytes(&pal));
    }

    #[test]
    fn colour_order_and_alpha() {
        let (_, pal) = draw(7, 8, 8);
        let s = scheme(&pal);
        let byte = |v: f32| (v * 255.0).round() as u8;
        let cols = colour_bytes(&pal);
        assert_eq!(cols[..3], s.accent.map(byte));
        assert_eq!(cols[15..], pal.bg.map(byte));
        assert_eq!(with_alpha(&[1, 2, 3, 4, 5, 6]), [1, 2, 3, 255, 4, 5, 6, 255]);
    }
}
