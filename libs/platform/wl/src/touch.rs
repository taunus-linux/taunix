//! Touch: raw [`Touch`] to a window's handler, else the first finger as Slint's pointer.
use sctk::seat::touch::TouchHandler;
use slint::platform::{PointerEventButton, WindowEvent};
use smithay_client_toolkit as sctk;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_touch::WlTouch;
use wayland_client::{Connection, QueueHandle};

use crate::keyboard;
use crate::state::{pos, to_slint, State};

/// Raw touch for windows that track several fingers themselves (the on-screen keyboard).
#[derive(Clone, Copy, Debug)]
pub enum Touch {
    Down { id: i32, x: f32, y: f32 },
    Move { id: i32, x: f32, y: f32 },
    Up { id: i32 },
    Cancel,
}

impl TouchHandler for State {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: u32,
        _: u32,
        surface: WlSurface,
        id: i32,
        p: (f64, f64),
    ) {
        let Some(w) = self.shared.find(&surface) else { return };
        let first = self.touches.values().all(|(s, _)| s != &surface);
        self.touches.insert(id, (surface, p));
        if first {
            keyboard::pointer_down(&w.window, pos(p));
        }
        if w.dispatch_touch(Touch::Down { id, x: p.0 as f32, y: p.1 as f32 }) || !first {
            return;
        }
        to_slint(&w, WindowEvent::PointerMoved { position: pos(p) });
        to_slint(
            &w,
            WindowEvent::PointerPressed { position: pos(p), button: PointerEventButton::Left },
        );
    }
    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: u32, _: u32, id: i32) {
        let Some((surface, p)) = self.touches.remove(&id) else { return };
        let Some(w) = self.shared.find(&surface) else { return };
        if w.dispatch_touch(Touch::Up { id }) {
            return;
        }
        if self.touches.values().all(|(s, _)| s != &surface) {
            to_slint(
                &w,
                WindowEvent::PointerReleased { position: pos(p), button: PointerEventButton::Left },
            );
            to_slint(&w, WindowEvent::PointerExited);
        }
    }
    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: u32,
        id: i32,
        p: (f64, f64),
    ) {
        let Some(entry) = self.touches.get_mut(&id) else { return };
        entry.1 = p;
        let surface = entry.0.clone();
        let Some(w) = self.shared.find(&surface) else { return };
        if w.dispatch_touch(Touch::Move { id, x: p.0 as f32, y: p.1 as f32 }) {
            return;
        }
        // only the oldest finger on a surface drives the pointer
        let lead = self.touches.iter().filter(|(_, (s, _))| s == &surface).map(|(i, _)| *i).min();
        if lead == Some(id) {
            to_slint(&w, WindowEvent::PointerMoved { position: pos(p) });
        }
    }
    fn shape(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: i32,
        _: f64,
        _: f64,
    ) {
    }
    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: i32, _: f64) {}
    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch) {
        let touched: Vec<_> = self.touches.drain().map(|(_, (s, _))| s).collect();
        for s in touched {
            if let Some(w) = self.shared.find(&s) {
                if !w.dispatch_touch(Touch::Cancel) {
                    to_slint(&w, WindowEvent::PointerExited);
                }
            }
        }
    }
}
