//! Auto exposure: exposure time first (up to a frame), then analogue gain, towards a mid-grey
//! average.
use crate::isp::Stats;

/// Linear average the picture aims at (18 % grey).
const TARGET: f32 = 0.18;
/// Frames a new setting takes to show up in the picture.
const LATENCY: u8 = 3;

pub struct Exposure {
    exp: (i32, i32),
    gain: (i32, i32),
    /// analogue gain that means 1x
    unity: i32,
    pub exposure: i32,
    pub gain_now: i32,
    wait: u8,
}

impl Exposure {
    /// `exp`, `gain`: (minimum, maximum, current) of the sensor's controls.
    pub fn new(exp: (i32, i32, i32), gain: (i32, i32, i32)) -> Exposure {
        let unity = gain.0.max(1);
        Exposure {
            exp: (exp.0, exp.1),
            gain: (gain.0, gain.1),
            unity,
            exposure: exp.2,
            gain_now: gain.2,
            wait: LATENCY,
        }
    }

    /// The measured frame; Some((exposure, gain)) when the sensor should change.
    pub fn update(&mut self, s: &Stats, wb: [f32; 3]) -> Option<(i32, i32)> {
        if self.wait > 0 {
            self.wait -= 1;
            return None;
        }
        let luma = 0.25 * s.r * wb[0] + 0.5 * s.g + 0.25 * s.b * wb[2];
        let target = if s.clipped > 0.05 { TARGET * 0.7 } else { TARGET };
        let ratio = (target / luma.max(1e-4)).clamp(0.25, 4.0);
        if (0.92..=1.08).contains(&ratio) {
            return None;
        }
        let now = self.exposure as f32 * self.gain_now as f32 / self.unity as f32;
        let lo = self.exp.0 as f32;
        let hi = self.exp.1 as f32 * self.gain.1 as f32 / self.unity as f32;
        let want = (now * ratio.powf(0.7)).clamp(lo, hi);
        let exposure = (want.min(self.exp.1 as f32).round() as i32).clamp(self.exp.0, self.exp.1);
        let gain = ((want / exposure as f32 * self.unity as f32).round() as i32)
            .clamp(self.gain.0, self.gain.1);
        if (exposure, gain) == (self.exposure, self.gain_now) {
            return None;
        }
        (self.exposure, self.gain_now, self.wait) = (exposure, gain, LATENCY);
        Some((exposure, gain))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(l: f32) -> Stats {
        Stats { r: l, g: l, b: l, clipped: 0.0 }
    }

    /// A scene whose brightness is proportional to exposure x gain.
    fn converge(scene: f32) -> Exposure {
        let mut e = Exposure::new((4, 3201, 1600), (128, 1984, 128));
        for _ in 0..200 {
            let l = (scene * e.exposure as f32 * e.gain_now as f32 / 128.0).min(1.0);
            e.update(&stats(l), [1.0; 3]);
        }
        e
    }

    #[test]
    fn dark_scenes_use_the_whole_frame_then_gain() {
        let e = converge(0.18 / 3201.0 / 4.0);
        assert_eq!(e.exposure, 3201);
        assert!((e.gain_now - 512).abs() < 50, "{}", e.gain_now);
    }

    #[test]
    fn bright_scenes_shorten_the_exposure_at_unity_gain() {
        let e = converge(0.18 / 200.0);
        assert_eq!(e.gain_now, 128);
        assert!((e.exposure - 200).abs() < 20, "{}", e.exposure);
    }

    #[test]
    fn waits_for_the_sensor() {
        let mut e = Exposure::new((4, 3201, 1600), (128, 1984, 128));
        assert_eq!(e.update(&stats(0.01), [1.0; 3]), None);
        e.wait = 0;
        assert!(e.update(&stats(0.01), [1.0; 3]).is_some());
        assert_eq!(e.update(&stats(0.01), [1.0; 3]), None);
        e.wait = 0;
        assert_eq!(e.update(&stats(0.18), [1.0; 3]), None);
    }
}
