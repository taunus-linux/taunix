//! The layout bounds overlay: after each frame, every element's rectangle is outlined straight into
//! the frame buffer with scissored clears (no shaders, works on any GL the renderer uses). Red: an
//! element, blue: a touch area, magenta corners like Android's "Show layout bounds".
use crate::tree::{Bounds, Kind};
use glow::HasContext;
use slint::{GraphicsAPI, RenderingState};
use std::cell::Cell;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

pub fn enabled() -> bool {
    ON.with(Cell::get)
}

/// Switch the overlay for every window of this app; true when it changed.
pub fn set_enabled(on: bool) -> bool {
    ON.with(|c| c.replace(on) != on)
}

/// What the overlay needs from a window each frame: its elements, its size in physical pixels
/// and the scale factor.
pub type Source = Box<dyn Fn() -> Option<(Vec<Bounds>, (u32, u32), f32)>>;

pub fn attach(window: &slint::Window, source: Source) {
    let mut gl: Option<glow::Context> = None;
    crate::hooks::on_render(window, move |state, api| {
        if !matches!(state, RenderingState::AfterRendering) || !enabled() {
            return;
        }
        let GraphicsAPI::NativeOpenGL { get_proc_address } = api else { return };
        let gl = gl.get_or_insert_with(|| unsafe {
            glow::Context::from_loader_function_cstr(|s| get_proc_address(s))
        });
        if let Some((rects, size, scale)) = source() {
            unsafe { draw(gl, &rects, size, scale) };
        }
    });
}

const RED: [f32; 3] = [1.0, 0.23, 0.19];
const BLUE: [f32; 3] = [0.2, 0.55, 1.0];
const MAGENTA: [f32; 3] = [1.0, 0.2, 0.9];
const CORNER: i32 = 8;

/// Outline `rects` (logical px, window coordinates) in a frame of `size` physical px.
unsafe fn draw(gl: &glow::Context, rects: &[Bounds], size: (u32, u32), scale: f32) {
    let had_scissor = gl.is_enabled(glow::SCISSOR_TEST);
    let mut clear = [0f32; 4];
    gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear);
    let mut sbox = [0i32; 4];
    gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut sbox);
    gl.enable(glow::SCISSOR_TEST);

    let frame_height = size.1 as i32;
    // a rectangle in top-left coordinates; GL counts from the bottom
    let fill = |x: i32, y: i32, w: i32, h: i32, c: [f32; 3]| {
        if w > 0 && h > 0 {
            gl.scissor(x, frame_height - y - h, w, h);
            gl.clear_color(c[0], c[1], c[2], 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
    };
    for b in rects {
        outline(b, scale, &fill);
    }

    gl.scissor(sbox[0], sbox[1], sbox[2], sbox[3]);
    if !had_scissor {
        gl.disable(glow::SCISSOR_TEST);
    }
    gl.clear_color(clear[0], clear[1], clear[2], clear[3]);
}

/// One element's edges and corners, as rectangles in physical px handed to `fill`.
fn outline(b: &Bounds, scale: f32, fill: &impl Fn(i32, i32, i32, i32, [f32; 3])) {
    let line = (scale.round() as i32).max(1);
    let (x, y) = ((b.x * scale).round() as i32, (b.y * scale).round() as i32);
    let (w, h) = ((b.w * scale).round() as i32, (b.h * scale).round() as i32);
    let c = if b.kind == Kind::Touch { BLUE } else { RED };
    fill(x, y, w, line, c);
    fill(x, y + h - line, w, line, c);
    fill(x, y, line, h, c);
    fill(x + w - line, y, line, h, c);
    let k = (CORNER * line).min(w / 2).min(h / 2);
    let t = 2 * line;
    for (cx, cy, dx, dy) in
        [(x, y, 1, 1), (x + w, y, -1, 1), (x, y + h, 1, -1), (x + w, y + h, -1, -1)]
    {
        let hx = if dx > 0 { cx } else { cx - k };
        let vy = if dy > 0 { cy } else { cy - k };
        fill(hx, if dy > 0 { cy } else { cy - t }, k, t, MAGENTA);
        fill(if dx > 0 { cx } else { cx - t }, vy, t, k, MAGENTA);
    }
}
