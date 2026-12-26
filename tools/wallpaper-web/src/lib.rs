//! `taunus_wallpaper::render` for the website, without wasm-bindgen: the page calls `render(seed, w, h)`, then reads
//! w×h RGBA pixels at `pixels()` and the colour scheme (6 RGB triples) at `colours()` from the module's memory.
use taunus_wallpaper::{render as draw, scheme};

static mut PIXELS: Vec<u8> = Vec::new();
static mut COLOURS: [u8; 18] = [0; 18];

/// Renders the wallpaper of `seed` at w×h, exactly as the device does. Returns false for a size of 0.
#[no_mangle]
pub extern "C" fn render(seed: u32, w: u32, h: u32) -> bool {
    if w == 0 || h == 0 {
        return false;
    }
    let (img, pal) = draw(seed as u64, w as usize, h as usize);
    let s = scheme(&pal);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut cols = [0u8; 18];
    for (i, c) in
        [s.accent, s.on_accent, s.background, s.surface, s.surface_high, pal.bg].iter().enumerate()
    {
        for k in 0..3 {
            cols[i * 3 + k] = byte(c[k]);
        }
    }
    let rgba: Vec<u8> = img.rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    // single-threaded module: nothing else touches these
    unsafe {
        PIXELS = rgba;
        COLOURS = cols;
    }
    true
}

#[no_mangle]
pub extern "C" fn pixels() -> *const u8 {
    unsafe { (*std::ptr::addr_of!(PIXELS)).as_ptr() }
}

/// accent, on_accent, background, surface, surface_high, wallpaper background
#[no_mangle]
pub extern "C" fn colours() -> *const u8 {
    std::ptr::addr_of!(COLOURS) as *const u8
}
