//! Questions about a surface and its place in the tree.
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::{get_parent, with_states};
use smithay::wayland::shell::xdg::{SurfaceCachedState, XdgToplevelSurfaceData};

pub(super) fn neg(p: Point<i32, Logical>) -> Point<i32, Logical> {
    (-p.x, -p.y).into()
}

pub(super) fn root(s: &WlSurface) -> WlSurface {
    let mut s = s.clone();
    while let Some(p) = get_parent(&s) {
        s = p;
    }
    s
}

pub(super) fn geometry(s: &WlSurface) -> Rectangle<i32, Logical> {
    with_states(s, |st| st.cached_state.get::<SurfaceCachedState>().current().geometry)
        .unwrap_or_default()
}

pub(super) fn initial_sent_toplevel(s: &WlSurface) -> bool {
    with_states(s, |st| {
        st.data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|d| d.lock().unwrap().initial_configure_sent)
    })
    .unwrap_or(false)
}
