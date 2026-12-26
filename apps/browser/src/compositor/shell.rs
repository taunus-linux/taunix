//! The xdg shell: the one window, its popups and where they go.
use super::state::St;
use super::surface::{geometry, neg};
use smithay::delegate_xdg_shell;
use smithay::reexports::wayland_server::protocol::{wl_seat, wl_surface::WlSurface};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgPopupSurfaceData, XdgShellHandler,
    XdgShellState,
};

impl XdgShellHandler for St {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        // one window: a newer one (GTK dialogs) replaces the picture only if the first is gone
        if self.toplevel.as_ref().is_none_or(|t| !t.alive()) {
            self.toplevel = Some(surface);
            self.configure_toplevel();
        }
    }
    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|s| s.geometry = self.constrain(&positioner));
        self.popups.push(surface);
    }
    fn grab(&mut self, _: PopupSurface, _: wl_seat::WlSeat, _: smithay::utils::Serial) {}
    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        let g = self.constrain(&positioner);
        surface.with_pending_state(|s| {
            s.geometry = g;
            s.positioner = positioner;
        });
        surface.send_repositioned(token);
        let _ = surface.send_pending_configure();
    }
    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if self.toplevel.as_ref() == Some(&surface) {
            self.toplevel = None;
        }
    }
}

impl St {
    /// Keeps a popup on our picture: flipped/slid back inside if it would stick out.
    fn constrain(&self, p: &PositionerState) -> Rectangle<i32, Logical> {
        let mut g = p.get_geometry();
        let (w, h) = self.size;
        if g.loc.y + g.size.h > h {
            // above the anchor instead (menus near the bottom)
            let above = p.anchor_rect.loc.y - g.size.h;
            g.loc.y = if above >= 0 { above } else { (h - g.size.h).max(0) };
        }
        if g.loc.x + g.size.w > w {
            g.loc.x = (w - g.size.w).max(0);
        }
        g.loc.x = g.loc.x.max(0);
        g
    }
}

pub(super) fn initial_sent_popup(s: &WlSurface) -> bool {
    with_states(s, |st| {
        st.data_map.get::<XdgPopupSurfaceData>().map(|d| d.lock().unwrap().initial_configure_sent)
    })
    .unwrap_or(false)
}

/// Where a popup's surface origin is on our picture (popups of popups: their parent's place first).
pub(super) fn popup_origin(p: &PopupSurface, top: &ToplevelSurface) -> Option<Point<i32, Logical>> {
    let parent = p.get_parent_surface()?;
    let parent_origin = if &parent == top.wl_surface() {
        neg(geometry(&parent).loc)
    } else {
        // a nested popup: find it among the known ones by walking the xdg parents
        let (grand, g) = with_states(&parent, |st| {
            st.data_map
                .get::<XdgPopupSurfaceData>()
                .map(|d| (d.lock().unwrap().parent.clone(), d.lock().unwrap().current.geometry))
        })?;
        let grand = grand?;
        let grand_origin =
            if &grand == top.wl_surface() { neg(geometry(&grand).loc) } else { return None };
        grand_origin + geometry(&grand).loc + g.loc - geometry(&parent).loc
    };
    let g = p.with_pending_state(|s| s.geometry);
    Some(parent_origin + geometry(&parent).loc + g.loc - geometry(p.wl_surface()).loc)
}

delegate_xdg_shell!(St);
