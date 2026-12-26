//! The other Wayland globals: surfaces and their commits, buffers, seat, output, clipboard.
use super::picture::PIXELS;
use super::shell::initial_sent_popup;
use super::state::{ClientState, St};
use super::surface::{initial_sent_toplevel, root};
use smithay::input::{SeatHandler, SeatState};
use smithay::reexports::wayland_server::protocol::{wl_buffer, wl_surface::WlSurface};
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{CompositorClientState, CompositorHandler, CompositorState};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::{
    delegate_compositor, delegate_data_device, delegate_output, delegate_seat, delegate_shm,
};

impl CompositorHandler for St {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor
    }
    /// popups, tooltips, `<select>` lists: their pixels go with them
    fn destroyed(&mut self, surface: &WlSurface) {
        PIXELS.with(|p| p.borrow_mut().remove(&surface.id()));
        self.dirty = true;
    }
    fn commit(&mut self, surface: &WlSurface) {
        let top = root(surface);
        // first commit of a role: the initial configure
        if let Some(t) = self.toplevel.clone().filter(|t| t.wl_surface() == &top) {
            if !initial_sent_toplevel(&top) {
                self.configure_toplevel();
                t.send_configure();
                self.focus_keyboard(top.clone());
            }
        }
        if let Some(p) = self.popups.iter().find(|p| p.wl_surface() == &top) {
            if !initial_sent_popup(&top) {
                let _ = p.send_configure();
            }
        }
        self.take_buffers(&top);
        self.dirty = true;
    }
}

impl BufferHandler for St {
    fn buffer_destroyed(&mut self, _: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for St {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl SeatHandler for St {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<St> {
        &mut self.seat_state
    }
}

impl OutputHandler for St {}

impl SelectionHandler for St {
    type SelectionUserData = ();
}
impl DataDeviceHandler for St {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}
impl ClientDndGrabHandler for St {}
impl ServerDndGrabHandler for St {}

delegate_compositor!(St);
delegate_shm!(St);
delegate_seat!(St);
delegate_output!(St);
delegate_data_device!(St);
