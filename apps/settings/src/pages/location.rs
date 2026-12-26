//! Location: where the device is, saved in settings.json `location` (Settings::location; the
//! weather skill reads it through taunus-skillsd). Found by name (Nominatim) or by moving the map
//! so the pin points at it.
use crate::report::save_setting;
use crate::{worker, Backend, MapTile, PlaceRow, SettingsWindow};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use taunus_core::settings::{Location, Settings};
use taunus_i18n::t;
use taunus_map::Map;

/// Zoom for a place that was found or saved (a town fills the map).
const PLACE_ZOOM: u8 = 12;

pub fn connect(ui: &SettingsWindow) -> Map {
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    let map = Map::new(move |m| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        b.set_map_tiles(taunus_map::tiles!(MapTile, m));
        b.set_map_loading(m.loading());
        b.set_map_error(m.error().into());
    });
    b.on_map_pan({
        let m = map.clone();
        move |dx, dy| m.pan(dx, dy)
    });
    b.on_map_zoom({
        let m = map.clone();
        move |by| m.zoom_by(by)
    });
    b.on_map_resized({
        let m = map.clone();
        move |w, h| m.resize(w, h)
    });

    let weak = ui.as_weak();
    b.on_loc_search(move |q| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        b.set_loc_error("".into());
        b.set_loc_searching(true);
        let (q, weak) = (q.to_string(), weak.clone());
        worker::spawn(move || {
            let r = taunus_map::geo::search(&q);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let b = ui.global::<Backend>();
                b.set_loc_searching(false);
                let rows: Vec<PlaceRow> = match r {
                    Ok(p) if p.is_empty() => {
                        b.set_loc_error(t!("location.not-found").into());
                        Vec::new()
                    }
                    Ok(p) => p
                        .into_iter()
                        .map(|p| PlaceRow {
                            name: p.name.into(),
                            lat: p.lat as f32,
                            lon: p.lon as f32,
                        })
                        .collect(),
                    Err(e) => {
                        b.set_loc_error(e.into());
                        Vec::new()
                    }
                };
                b.set_loc_results(ModelRc::new(VecModel::from(rows)));
            });
        });
    });

    let weak = ui.as_weak();
    let m = map.clone();
    b.on_loc_pick(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        if let Some(p) = b.get_loc_results().row_data(i as usize) {
            m.set_center(p.lat as f64, p.lon as f64, PLACE_ZOOM);
            b.set_loc_results(ModelRc::default());
        }
    });

    let weak = ui.as_weak();
    let m = map.clone();
    b.on_loc_use(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        b.set_loc_saving(true);
        b.set_loc_error("".into());
        let (lat, lon, _) = m.center();
        let weak = weak.clone();
        worker::spawn(move || {
            // the name of the town there; without one the coordinates stand for it
            let name = taunus_map::geo::reverse(lat, lon)
                .ok()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("{lat:.4}, {lon:.4}"));
            let here = Location { lat: round(lat), lon: round(lon), name };
            let saved = Settings::save([("location".into(), here.to_json())]);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let b = ui.global::<Backend>();
                b.set_loc_saving(false);
                match saved {
                    Ok(_) => b.set_loc_name(here.name.into()),
                    Err(e) => b.set_loc_error(e.to_string().into()),
                }
            });
        });
    });

    let weak = ui.as_weak();
    b.on_loc_remove(move || {
        save_setting("location", serde_json::Value::Null);
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_loc_name("".into());
        }
    });

    let weak = ui.as_weak();
    b.on_loc_retry(move || {
        if let Some(ui) = weak.upgrade() {
            probe(&ui);
        }
    });
    map
}

/// The page opened: what is saved, and whether the map can be shown.
pub fn opened(ui: &SettingsWindow, map: &Map) {
    let b = ui.global::<Backend>();
    let saved = Settings::load().location();
    b.set_loc_name(saved.as_ref().map(|l| l.name.as_str()).unwrap_or("").into());
    b.set_loc_results(ModelRc::default());
    b.set_loc_error("".into());
    if let Some(l) = saved {
        map.set_center(l.lat, l.lon, PLACE_ZOOM);
    }
    if b.get_loc_state() != "online" {
        probe(ui);
    }
}

/// Tries the tile server (3 s): "online" shows the map, "offline" the Wi-Fi notice.
fn probe(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    b.set_loc_state("checking".into());
    let weak = ui.as_weak();
    worker::spawn(move || {
        let ok = taunus_map::reachable();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.global::<Backend>().set_loc_state(if ok { "online" } else { "offline" }.into());
        });
    });
}

/// ~10 m is plenty for the weather (and says less about the house).
fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}
