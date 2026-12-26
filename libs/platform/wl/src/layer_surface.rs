//! Layer-shell events: configure/closed, and the sync that marks older configures as stale.
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{self, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, ZwlrLayerSurfaceV1,
};

use crate::state::State;

impl wayland_client::Dispatch<ZwlrLayerShellV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrLayerShellV1,
        _: zwlr_layer_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Layer surfaces carry their wl_surface. Not sctk's LayerSurface: that one acks every configure on
/// arrival, stale ones included (see `Layer::stale`).
impl wayland_client::Dispatch<ZwlrLayerSurfaceV1, WlSurface> for State {
    fn event(
        st: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        ev: zwlr_layer_surface_v1::Event,
        wl: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(w) = st.shared.find(wl) else { return };
        match ev {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                if w.stale.get() > 0 {
                    return;
                }
                layer.ack_configure(serial);
                w.configure(width, height);
            }
            zwlr_layer_surface_v1::Event::Closed => {
                w.configured.set(false);
                w.mapped.set(false);
            }
            _ => {}
        }
    }
}

/// The wl_display.sync sent with an unmap: every configure from before it is in.
pub(crate) struct UnmapSync(pub(crate) WlSurface);

impl wayland_client::Dispatch<WlCallback, UnmapSync> for State {
    fn event(
        st: &mut Self,
        _: &WlCallback,
        ev: wl_callback::Event,
        UnmapSync(wl): &UnmapSync,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = ev {
            if let Some(w) = st.shared.find(wl) {
                w.stale.set(w.stale.get().saturating_sub(1));
            }
        }
    }
}
