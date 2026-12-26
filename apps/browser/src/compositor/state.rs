//! What the compositor knows: its Wayland globals, the client's window and popups, and the host.
use super::surface::initial_sent_toplevel;
use super::Out;
use smithay::input::keyboard::KeyboardHandle;
use smithay::input::pointer::PointerHandle;
use smithay::input::touch::TouchHandle;
use smithay::input::{Seat, SeatState};
use smithay::output::{Mode, Output};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, DisconnectReason, ObjectId,
};
use smithay::reexports::wayland_server::protocol::{wl_callback, wl_surface::WlSurface};
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::utils::{Logical, Point};
use smithay::wayland::compositor::{CompositorClientState, CompositorState};
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::shell::xdg::{PopupSurface, ToplevelSurface, XdgShellState};
use smithay::wayland::shm::ShmState;
use std::collections::HashMap;
use std::time::Instant;

#[derive(Default)]
pub(super) struct ClientState {
    pub(super) compositor: CompositorClientState,
}
impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

#[derive(Default)]
pub(super) struct TextInput {
    pub(super) serial: u32,
    pub(super) pending: Option<bool>,
    pub(super) enabled: bool,
}

/// A popup surface, its origin on the picture and its size.
pub(super) type PopupAt = (WlSurface, Point<i32, Logical>, (i32, i32));

pub(super) struct St {
    pub(super) dh: DisplayHandle,
    pub(super) compositor: CompositorState,
    pub(super) xdg: XdgShellState,
    pub(super) shm: ShmState,
    pub(super) seat_state: SeatState<St>,
    pub(super) _output_state: OutputManagerState,
    /// GTK needs a clipboard to start (copy/paste works inside the page)
    pub(super) data_device: DataDeviceState,
    pub(super) output: Output,
    /// kept alive with its keyboard, pointer and touch
    pub(super) _seat: Seat<St>,
    pub(super) keyboard: KeyboardHandle<St>,
    pub(super) pointer: PointerHandle<St>,
    pub(super) touch: TouchHandle<St>,
    pub(super) size: (i32, i32),
    pub(super) toplevel: Option<ToplevelSurface>,
    pub(super) popups: Vec<PopupSurface>,
    /// where each popup surface was drawn last (for input)
    pub(super) popup_at: Vec<PopupAt>,
    pub(super) callbacks: Vec<wl_callback::WlCallback>,
    pub(super) dirty: bool,
    /// a picture went to the host and is not on screen yet
    pub(super) waiting: Option<Instant>,
    pub(super) text_inputs: Vec<zwp_text_input_v3::ZwpTextInputV3>,
    pub(super) ti: HashMap<ObjectId, TextInput>,
    pub(super) editing: bool,
    pub(super) touching: Option<(WlSurface, Point<f64, Logical>)>,
    pub(super) start: Instant,
    pub(super) out: Box<dyn FnMut(Out) + Send>,
    /// the host dropped its WebView
    pub(super) quit: bool,
}

impl St {
    pub(super) fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    pub(super) fn configure_toplevel(&self) {
        let Some(t) = &self.toplevel else { return };
        let (w, h) = self.size;
        t.with_pending_state(|s| {
            s.size = Some((w, h).into());
            s.states.set(xdg_toplevel::State::Fullscreen);
            s.states.set(xdg_toplevel::State::Activated);
        });
        if initial_sent_toplevel(t.wl_surface()) {
            t.send_pending_configure();
        }
    }

    pub(super) fn resize(&mut self, w: i32, h: i32) {
        let (w, h) = (w.max(1), h.max(1));
        if (w, h) != self.size {
            self.size = (w, h);
            let mode = Mode { size: (w, h).into(), refresh: 60_000 };
            self.output.change_current_state(Some(mode), None, None, None);
            self.output.set_preferred(mode);
            self.configure_toplevel();
        }
    }

    pub(super) fn set_editing(&mut self) {
        let e = self.ti.values().any(|t| t.enabled);
        if e != self.editing {
            self.editing = e;
            (self.out)(Out::Editing(e));
        }
    }
}
