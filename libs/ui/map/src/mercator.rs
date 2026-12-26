//! Web Mercator, as OpenStreetMap's tiles use it: the world is 256 × 2^zoom pixels square.
use std::f64::consts::PI;

pub const TILE: u32 = 256;

pub fn world(zoom: u8) -> f64 {
    TILE as f64 * (1u64 << zoom) as f64
}

/// World pixel x of a longitude in degrees. `zoom` must be below 64 (also for the three below).
pub fn world_x(lon: f64, zoom: u8) -> f64 {
    (lon + 180.0) / 360.0 * world(zoom)
}

/// World pixel y of a latitude in degrees, clamped to the projection's ±85.0511°.
pub fn world_y(lat: f64, zoom: u8) -> f64 {
    let lat = lat.clamp(-85.0511, 85.0511).to_radians();
    (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0 * world(zoom)
}

/// Longitude in degrees of a world pixel x (the inverse of [`world_x`]).
pub fn lon_of(x: f64, zoom: u8) -> f64 {
    x / world(zoom) * 360.0 - 180.0
}

/// Latitude in degrees of a world pixel y (the inverse of [`world_y`]).
pub fn lat_of(y: f64, zoom: u8) -> f64 {
    let n = PI * (1.0 - 2.0 * y / world(zoom));
    n.sinh().atan().to_degrees()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, PartialEq)]
pub struct Visible {
    pub key: Key,
    /// top-left corner in the view
    pub x: f64,
    pub y: f64,
}

/// The tiles covering a `w`×`h` view centred on world pixel (cx, cy); x wraps around the world.
pub fn visible(cx: f64, cy: f64, zoom: u8, w: f64, h: f64) -> Vec<Visible> {
    let n = 1i64 << zoom;
    let t = TILE as f64;
    // whole pixels: tiles never sit between pixels (seams, shimmer)
    let (left, top) = ((cx - w / 2.0).round(), (cy - h / 2.0).round());
    let (tx0, tx1) = ((left / t).floor() as i64, ((left + w) / t).ceil() as i64 - 1);
    let (ty0, ty1) =
        (((top / t).floor() as i64).max(0), (((top + h) / t).ceil() as i64 - 1).min(n - 1));
    let mut out = Vec::new();
    for ty in ty0..=ty1 {
        for tx in tx0..=tx1 {
            let key = Key { z: zoom, x: tx.rem_euclid(n) as u32, y: ty as u32 };
            out.push(Visible { key, x: tx as f64 * t - left, y: ty as f64 * t - top });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for (lat, lon) in [(50.1109, 8.6821), (-33.8688, 151.2093), (0.0, 0.0), (64.1466, -21.9426)]
        {
            for z in [2, 10, 18] {
                assert!((lat_of(world_y(lat, z), z) - lat).abs() < 1e-9);
                assert!((lon_of(world_x(lon, z), z) - lon).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn tiles_of_a_view() {
        // zoom 1: 2×2 tiles of 512 px; a 512×512 view on the middle shows all four
        let v = visible(256.0, 256.0, 1, 512.0, 512.0);
        assert_eq!(v.len(), 4);
        assert_eq!(v[0], Visible { key: Key { z: 1, x: 0, y: 0 }, x: 0.0, y: 0.0 });
        // Frankfurt at zoom 12 is tile 2146/1387 (as on openstreetmap.org)
        let (x, y) = (world_x(8.6821, 12), world_y(50.1109, 12));
        assert_eq!(((x / 256.0) as u32, (y / 256.0) as u32), (2146, 1387));
        // across the date line x wraps
        let v = visible(10.0, 256.0, 1, 100.0, 10.0);
        assert_eq!(v[0].key.x, 1);
    }
}
