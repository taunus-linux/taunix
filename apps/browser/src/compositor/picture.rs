//! The picture: each surface's pixels, copied from its buffers and composed into one image.
use super::dump::dump;
use super::shell::popup_origin;
use super::state::St;
use super::surface::{geometry, neg};
use super::Out;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::{wl_buffer, wl_shm, wl_surface::WlSurface};
use smithay::reexports::wayland_server::Resource;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::{
    with_surface_tree_downward, BufferAssignment, SubsurfaceCachedState, SurfaceAttributes,
    TraversalAction,
};
use smithay::wayland::shm::with_buffer_contents;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

/// Pixels of one surface (RGBA, premultiplied), copied from its last buffer.
#[derive(Default)]
pub(super) struct Pixels {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

thread_local! {
    pub(super) static PIXELS: RefCell<HashMap<ObjectId, Pixels>> = RefCell::new(HashMap::new());
}

impl St {
    /// Takes the new buffers of every surface of the tree below `top`.
    pub(super) fn take_buffers(&mut self, top: &WlSurface) {
        let mut cbs = vec![];
        with_surface_tree_downward(
            top,
            (),
            |_, _, _| TraversalAction::DoChildren(()),
            |s, states, _| {
                let mut g = states.cached_state.get::<SurfaceAttributes>();
                let attrs = g.current();
                cbs.append(&mut attrs.frame_callbacks);
                match attrs.buffer.take() {
                    Some(BufferAssignment::NewBuffer(b)) => {
                        copy_buffer(s, &b);
                        b.release();
                    }
                    Some(BufferAssignment::Removed) => {
                        PIXELS.with(|p| p.borrow_mut().remove(&s.id()));
                    }
                    None => {}
                }
            },
            |_, _, _| true,
        );
        self.callbacks.extend(cbs);
    }

    /// Composes toplevel + popups into one picture and hands it to the host.
    pub(super) fn compose(&mut self) {
        let Some(t) = self.toplevel.clone() else { return };
        let (w, h) = self.size;
        let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
        {
            let dst = out.make_mut_bytes();
            // white below the page while it has no picture yet
            dst.fill(255);
            let g = geometry(t.wl_surface());
            draw_tree(dst, w, h, t.wl_surface(), neg(g.loc), true);
            self.popups.retain(|p| p.alive());
            self.popup_at.clear();
            for p in self.popups.clone() {
                let Some(at) = popup_origin(&p, &t) else { continue };
                draw_tree(dst, w, h, p.wl_surface(), at, false);
                let size = PIXELS
                    .with(|px| px.borrow().get(&p.wl_surface().id()).map(|x| (x.w, x.h)))
                    .unwrap_or((0, 0));
                self.popup_at.push((p.wl_surface().clone(), at, size));
            }
        }
        self.dirty = false;
        self.waiting = Some(Instant::now());
        dump(&out);
        (self.out)(Out::Frame(out));
    }
}

fn draw_tree(
    dst: &mut [u8],
    w: i32,
    h: i32,
    top: &WlSurface,
    at: Point<i32, Logical>,
    opaque_first: bool,
) {
    let mut first = opaque_first;
    with_surface_tree_downward(
        top,
        at,
        |_, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
            }
            TraversalAction::DoChildren(loc)
        },
        |s, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
            }
            PIXELS.with(|p| {
                if let Some(px) = p.borrow().get(&s.id()) {
                    blit(dst, w, h, px, loc.x, loc.y, first);
                }
            });
            first = false;
        },
        |_, _, _| true,
    );
}

/// Copies (or blends, premultiplied "over") `src` into `dst` at (x, y).
fn blit(dst: &mut [u8], w: i32, h: i32, src: &Pixels, x: i32, y: i32, copy: bool) {
    let x0 = x.max(0);
    let x1 = (x + src.w).min(w);
    if x1 <= x0 {
        return;
    }
    for sy in 0..src.h {
        let dy = y + sy;
        if dy < 0 || dy >= h {
            continue;
        }
        let s =
            &src.px[((sy * src.w + (x0 - x)) * 4) as usize..((sy * src.w + (x1 - x)) * 4) as usize];
        let d = &mut dst[((dy * w + x0) * 4) as usize..((dy * w + x1) * 4) as usize];
        if copy {
            d.copy_from_slice(s);
        } else {
            for (d, s) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
                let a = s[3] as u32;
                if a == 255 {
                    d.copy_from_slice(s);
                } else if a != 0 {
                    for i in 0..4 {
                        d[i] = (s[i] as u32 + d[i] as u32 * (255 - a) / 255) as u8;
                    }
                }
            }
        }
    }
}

/// wl_shm ARGB/XRGB8888 (bytes B,G,R,A) → RGBA premultiplied.
pub(super) fn copy_buffer(s: &WlSurface, b: &wl_buffer::WlBuffer) {
    let r = with_buffer_contents(b, |ptr, len, d| {
        let (w, h, stride) = (d.width, d.height, d.stride);
        let opaque = d.format == wl_shm::Format::Xrgb8888;
        let src = unsafe {
            std::slice::from_raw_parts(ptr.add(d.offset as usize), len - d.offset as usize)
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            let row = &src[(y * stride) as usize..(y * stride + w * 4) as usize];
            let out = &mut px[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
            for (o, i) in out.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                o[0] = i[2];
                o[1] = i[1];
                o[2] = i[0];
                o[3] = if opaque { 255 } else { i[3] };
            }
        }
        Pixels { w, h, px }
    });
    match r {
        Ok(px) => PIXELS.with(|p| {
            p.borrow_mut().insert(s.id(), px);
        }),
        Err(e) => eprintln!("taunus-browser: buffer: {e:?} (only wl_shm is supported)"),
    }
}
