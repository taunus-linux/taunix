//! The sctk dispatch state: what the compositor's events are handled on.
use std::collections::HashMap;
use std::rc::Rc;

use sctk::compositor::CompositorHandler;
use sctk::output::{OutputHandler, OutputState};
use sctk::registry::{ProvidesRegistryState, RegistryState};
use sctk::seat::SeatState;
use slint::platform::WindowEvent;
use slint::LogicalPosition;
use smithay_client_toolkit as sctk;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::{wl_output, wl_pointer, wl_touch::WlTouch};
use wayland_client::{Connection, QueueHandle};

use crate::keyboard;
use crate::platform::Shared;
use crate::window::{tracing, Layer};

pub(crate) struct State {
    pub(crate) registry: RegistryState,
    pub(crate) outputs: OutputState,
    pub(crate) seats: SeatState,
    pub(crate) shared: Rc<Shared>,
    pub(crate) touch: Option<WlTouch>,
    pub(crate) pointer: Option<wl_pointer::WlPointer>,
    pub(crate) kbd: keyboard::Kbd,
    /// finger id -> (surface it went down on, last position)
    pub(crate) touches: HashMap<i32, (WlSurface, (f64, f64))>,
    pub(crate) pointer_on: Option<WlSurface>,
    pub(crate) pointer_pos: (f64, f64),
    /// left button down on a window with a touch handler: it gets the drag as finger -1
    pub(crate) pointer_held: bool,
}

pub(crate) fn pos(p: (f64, f64)) -> LogicalPosition {
    LogicalPosition::new(p.0 as f32, p.1 as f32)
}

/// Slint calls can re-enter the platform (new windows, input regions): run them with no borrow
/// held.
pub(crate) fn to_slint(win: &Rc<Layer>, ev: WindowEvent) {
    win.window.dispatch_event(ev);
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        if let Some(w) = self.shared.find(surface) {
            if tracing() {
                if let Some(t) = w.frame_pending.get() {
                    eprintln!(
                        "taunus-wl: frame done {:.1} ms after commit",
                        t.elapsed().as_secs_f64() * 1000.0
                    );
                }
            }
            w.frame_pending.set(None);
        }
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        self.update_output(&self.shared.conn.clone(), &self.shared.qh.clone(), o);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        if let Some(info) = self.outputs.info(&o) {
            if let Some((w, h)) = info.logical_size {
                self.shared.screen.set(Some((w as u32, h as u32)));
            }
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    sctk::registry_handlers![OutputState, SeatState];
}

sctk::delegate_compositor!(State);
sctk::delegate_output!(State);
sctk::delegate_seat!(State);
sctk::delegate_touch!(State);
sctk::delegate_pointer!(State);
sctk::delegate_registry!(State);
