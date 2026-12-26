//! OpenStreetMap for Taunus apps: the theme's `MapView` draws what [`Map`] says (tiles and where
//! they go), and [`geo`] finds places by name. Tiles come from tile.openstreetmap.org (cached on
//! disk, source.rs); its usage policy wants a real User-Agent, caching and the "© OpenStreetMap
//! contributors" credit (MapView shows it).
//!
//! ```text
//! // .slint: MapView { tiles: Backend.map-tiles; pan(dx, dy) => { Backend.map-pan(dx, dy) } ... }
//! let map = taunus_map::Map::new(move |m| {
//!     b.set_map_tiles(taunus_map::tiles!(MapTile, m));
//!     b.set_map_loading(m.loading()); ..
//! });
//! // zoom → zoom_by, resized → resize
//! b.on_map_pan({ let m = map.clone(); move |dx, dy| m.pan(dx, dy) });
//! ```
mod decode;
pub mod geo;
mod mercator;
mod source;
mod tiles;

pub use mercator::{lat_of, lon_of, world_x, world_y, TILE};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// Sent with every request to OpenStreetMap's servers (their policy: say who you are).
pub const USER_AGENT: &str = "TaunusLinux/0.1 (+https://github.com/taunus-linux/taunix)";
pub const MIN_ZOOM: u8 = 2;
pub const MAX_ZOOM: u8 = 18;

/// A tile in the view: its picture and its top-left corner (logical pixels from the view's
/// top-left).
pub struct Placed {
    pub img: slint::Image,
    pub x: f32,
    pub y: f32,
}

struct View {
    /// the centre in world pixels at `zoom`
    cx: f64,
    cy: f64,
    zoom: u8,
    w: f32,
    h: f32,
}

struct Shared {
    view: RefCell<View>,
    tiles: tiles::Tiles,
    update: Box<dyn Fn(&Map)>,
}

/// A map view (UI thread). `update` runs whenever what it shows changed (moved, zoomed, a tile
/// arrived): set MapView's `tiles` (with [`tiles!`]), `loading` and `error` there.
#[derive(Clone)]
pub struct Map(Rc<Shared>);

impl Map {
    /// Starts at zoom 3 over Europe, with no size: nothing is wanted until [`Map::resize`].
    pub fn new(update: impl Fn(&Map) + 'static) -> Map {
        let z = 3;
        let shared = Rc::new_cyclic(|weak: &Weak<Shared>| {
            let weak = weak.clone();
            Shared {
                view: RefCell::new(View {
                    cx: world_x(10.0, z),
                    cy: world_y(50.0, z),
                    zoom: z,
                    w: 0.0,
                    h: 0.0,
                }),
                tiles: tiles::Tiles::new(move || {
                    if let Some(s) = weak.upgrade() {
                        Map(s).changed();
                    }
                }),
                update: Box::new(update),
            }
        });
        Map(shared)
    }

    fn changed(&self) {
        (self.0.update)(self)
    }

    /// The view's size in logical pixels.
    pub fn resize(&self, w: f32, h: f32) {
        {
            let mut v = self.0.view.borrow_mut();
            if (v.w, v.h) == (w, h) {
                return;
            }
            (v.w, v.h) = (w, h);
        }
        self.changed();
    }

    /// The map moved by (dx, dy) pixels with the finger: the centre goes the other way.
    pub fn pan(&self, dx: f32, dy: f32) {
        {
            let mut v = self.0.view.borrow_mut();
            let size = mercator::world(v.zoom);
            v.cx = (v.cx - dx as f64).rem_euclid(size);
            v.cy = (v.cy - dy as f64).clamp(0.0, size);
        }
        self.changed();
    }

    /// Zooms in (`by` > 0) or out around the centre, within MIN_ZOOM..=MAX_ZOOM.
    pub fn zoom_by(&self, by: i32) {
        let (lat, lon, z) = self.center();
        self.set_center(lat, lon, (z as i32 + by).clamp(MIN_ZOOM as i32, MAX_ZOOM as i32) as u8);
    }

    /// Shows (lat, lon) in degrees in the middle; `zoom` is clamped to MIN_ZOOM..=MAX_ZOOM.
    pub fn set_center(&self, lat: f64, lon: f64, zoom: u8) {
        let zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        {
            let mut v = self.0.view.borrow_mut();
            (v.cx, v.cy, v.zoom) = (world_x(lon, zoom), world_y(lat, zoom), zoom);
        }
        self.changed();
    }

    /// (lat, lon, zoom) of the centre (where the pin points).
    pub fn center(&self) -> (f64, f64, u8) {
        let v = self.0.view.borrow();
        (lat_of(v.cy, v.zoom), lon_of(v.cx, v.zoom), v.zoom)
    }

    /// The tiles to draw now (those loaded; the rest are on their way).
    pub fn tiles(&self) -> Vec<Placed> {
        let v = self.0.view.borrow();
        let wanted = mercator::visible(v.cx, v.cy, v.zoom, v.w as f64, v.h as f64);
        let t = &self.0.tiles;
        t.keep(v.zoom, &wanted);
        wanted
            .into_iter()
            .filter_map(|w| t.get(w.key).map(|img| Placed { img, x: w.x as f32, y: w.y as f32 }))
            .collect()
    }

    /// Tiles are being fetched.
    pub fn loading(&self) -> bool {
        self.0.tiles.busy()
    }

    /// The last fetch failed ("" = fine).
    pub fn error(&self) -> String {
        self.0.tiles.error()
    }
}

/// Whether the tile server can be reached (blocks up to 3 s; not on the UI thread).
pub fn reachable() -> bool {
    source::fetch(0, 0, 0, std::time::Duration::from_secs(3)).is_ok()
}

/// The theme's `[MapTile]` for a [`Map`]: `tiles!(MapTile, map)` (Slint structs are generated per
/// app).
#[macro_export]
macro_rules! tiles {
    ($tile:ident, $map:expr) => {{
        let v: Vec<$tile> = ($map)
            .tiles()
            .into_iter()
            .map(|t| $tile { img: t.img, x: t.x, y: t.y, size: $crate::TILE as f32 })
            .collect();
        slint::ModelRc::new(slint::VecModel::from(v))
    }};
}
