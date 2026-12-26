//! Mouse events; a window with a touch handler gets a left drag as finger -1.
use sctk::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use slint::platform::{PointerEventButton, WindowEvent};
use smithay_client_toolkit as sctk;
use wayland_client::protocol::wl_pointer;
use wayland_client::{Connection, QueueHandle};

use crate::keyboard;
use crate::state::{pos, to_slint, State};
use crate::touch::Touch;

/// evdev button code → Slint button.
fn slint_button(code: u32) -> PointerEventButton {
    match code {
        0x110 => PointerEventButton::Left,
        0x111 => PointerEventButton::Right,
        0x112 => PointerEventButton::Middle,
        _ => PointerEventButton::Other,
    }
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            let Some(w) = self.shared.find(&ev.surface) else { continue };
            let p = pos(ev.position);
            if matches!(ev.kind, PointerEventKind::Press { .. }) {
                keyboard::pointer_down(&w.window, p);
            }
            match ev.kind {
                PointerEventKind::Enter { .. } => {
                    self.pointer_on = Some(ev.surface.clone());
                    to_slint(&w, WindowEvent::PointerMoved { position: p });
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_on = None;
                    to_slint(&w, WindowEvent::PointerExited);
                }
                PointerEventKind::Motion { .. } => {
                    self.pointer_pos = ev.position;
                    if self.pointer_held && w.dispatch_touch(Touch::Move { id: -1, x: p.x, y: p.y })
                    {
                        continue;
                    }
                    to_slint(&w, WindowEvent::PointerMoved { position: p });
                }
                PointerEventKind::Press { button: 0x110, .. }
                    if w.dispatch_touch(Touch::Down { id: -1, x: p.x, y: p.y }) =>
                {
                    self.pointer_held = true;
                }
                PointerEventKind::Release { button: 0x110, .. } if self.pointer_held => {
                    self.pointer_held = false;
                    w.dispatch_touch(Touch::Up { id: -1 });
                }
                PointerEventKind::Press { button, .. }
                | PointerEventKind::Release { button, .. } => {
                    let b = slint_button(button);
                    let e = if matches!(ev.kind, PointerEventKind::Press { .. }) {
                        WindowEvent::PointerPressed { position: p, button: b }
                    } else {
                        WindowEvent::PointerReleased { position: p, button: b }
                    };
                    to_slint(&w, e);
                }
                PointerEventKind::Axis { vertical, horizontal, .. } => {
                    to_slint(
                        &w,
                        WindowEvent::PointerScrolled {
                            position: p,
                            delta_x: -horizontal.absolute as f32,
                            delta_y: -vertical.absolute as f32,
                        },
                    );
                }
            }
        }
    }
}
