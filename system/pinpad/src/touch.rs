//! Touch coordinates: from the controller's raw values to the window, with the device profile's
//! calibration and the display rotation, as the compositor does it (this program does not take its
//! input from the compositor).

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axis {
    pub min: i32,
    pub max: i32,
}

impl Axis {
    fn unit(&self, v: i32) -> f32 {
        if self.max <= self.min {
            return 0.0;
        }
        ((v - self.min) as f32 / (self.max - self.min) as f32).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchMap {
    pub x: Axis,
    pub y: Axis,
    /// the profile's `[touch] calibration` (libinput's matrix: the first two rows)
    pub calibration: Option<[f32; 6]>,
    /// the profile's `[display] rotation`
    pub rotation: u16,
}

impl TouchMap {
    /// Where a touch at raw (x, y) is in a window of `size`. The rotation turns panel space into
    /// window space the way that makes athena's calibration (which the profile says cancels the
    /// compositor's turn) the identity.
    pub fn logical(&self, raw: (i32, i32), size: (f32, f32)) -> (f32, f32) {
        let (x, y) = (self.x.unit(raw.0), self.y.unit(raw.1));
        let (u, v) = match self.calibration {
            Some([a, b, c, d, e, f]) => (a * x + b * y + c, d * x + e * y + f),
            None => (x, y),
        };
        let (u, v) = (u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let (lx, ly) = match self.rotation % 360 {
            90 => (1.0 - v, u),
            180 => (1.0 - u, 1.0 - v),
            270 => (v, 1.0 - u),
            _ => (u, v),
        };
        (lx * size.0, ly * size.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (1280.0, 800.0);

    fn map(calibration: Option<[f32; 6]>, rotation: u16) -> TouchMap {
        TouchMap {
            x: Axis { min: 0, max: 1000 },
            y: Axis { min: 0, max: 500 },
            calibration,
            rotation,
        }
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5
    }

    #[test]
    fn athena_profile_is_the_identity() {
        // devices/athena/device.toml: calibration cancels rotation 270
        let m = map(Some([0.0, -1.0, 1.0, 1.0, 0.0, 0.0]), 270);
        assert!(near(m.logical((0, 0), SIZE), (0.0, 0.0)));
        assert!(near(m.logical((1000, 500), SIZE), (1280.0, 800.0)));
        assert!(near(m.logical((250, 375), SIZE), (320.0, 600.0)));
    }

    #[test]
    fn rotations_and_no_calibration() {
        assert!(near(map(None, 0).logical((500, 250), SIZE), (640.0, 400.0)));
        assert!(near(map(None, 180).logical((0, 0), SIZE), (1280.0, 800.0)));
        // the top right corner of the panel goes to opposite corners of the window for 90 and 270
        assert!(near(map(None, 90).logical((1000, 0), SIZE), (1280.0, 800.0)));
        assert!(near(map(None, 270).logical((1000, 0), SIZE), (0.0, 0.0)));
    }

    #[test]
    fn out_of_range_is_clamped() {
        let m = map(None, 0);
        assert!(near(m.logical((-50, 9999), SIZE), (0.0, 800.0)));
        assert_eq!(Axis { min: 5, max: 5 }.unit(5), 0.0);
    }
}
