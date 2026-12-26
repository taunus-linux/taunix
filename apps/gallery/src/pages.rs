//! What feeds the pages that show live things: the map and the camera.
use crate::{CameraState, Gallery, MapTile};
use slint::ComponentHandle;

const CAMERA_PAGE: i32 = 5;

pub fn wire_map(ui: &Gallery) {
    let weak = ui.as_weak();
    let map = taunus_map::Map::new(move |m| {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_map_tiles(taunus_map::tiles!(MapTile, m));
        ui.set_map_loading(m.loading());
        ui.set_map_error(m.error().into());
        let (lat, lon, z) = m.center();
        ui.set_map_where(format!("{lat:.4}, {lon:.4} · zoom {z}").into());
    });
    map.set_center(50.1109, 8.6821, 11);
    ui.on_map_pan({
        let m = map.clone();
        move |dx, dy| m.pan(dx, dy)
    });
    ui.on_map_zoom({
        let m = map.clone();
        move |by| m.zoom_by(by)
    });
    ui.on_map_resized(move |w, h| map.resize(w, h));
}

/// The camera runs only while its page is shown.
pub fn wire_camera(ui: &Gallery) {
    let camera = std::cell::RefCell::new(None::<taunus_camera::Viewfinder>);
    let weak = ui.as_weak();
    ui.on_page_changed(move |page| {
        let on = page == CAMERA_PAGE;
        if on == camera.borrow().is_some() {
            return;
        }
        *camera.borrow_mut() = None; // stops the old one first
        if on {
            let weak = weak.clone();
            *camera.borrow_mut() = Some(taunus_camera::Viewfinder::start(move |state, frame| {
                let Some(ui) = weak.upgrade() else { return };
                if let taunus_camera::State::Error(e) = &state {
                    ui.set_camera_message(e.into());
                }
                ui.set_camera_state(taunus_camera::view_state!(CameraState, state));
                if let Some(f) = frame {
                    ui.set_camera_frame(f);
                }
            }));
        }
    });
}
