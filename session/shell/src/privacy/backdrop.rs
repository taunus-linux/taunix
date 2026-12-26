//! The strip along the edge: nothing on the home screen, glass behind system apps, sampled from
//! the app's own edge otherwise.
use super::{Backdrop, BAR};
use crate::capture::{grim, parse_ppm};
use crate::{with, Shell};
use std::time::Duration;
use taunus_nav::State;

impl Shell {
    pub fn refresh_backdrop(&mut self) {
        let home = self.nav.state == State::Home;
        if home != self.privacy.home {
            self.privacy.home = home;
            self.privacy_render();
        }
        let mut mode = Backdrop::None;
        if self.privacy.bar && self.nav.state == State::App {
            let app_id = self
                .front()
                .and_then(|h| self.tops.get(&h))
                .map(|t| t.app_id.clone())
                .unwrap_or_default();
            mode = if app_id == taunus_core::SETTINGS_APP_ID || app_id == taunus_core::SETUP_APP_ID
            {
                Backdrop::System
            } else {
                Backdrop::Sampled
            };
        }
        if mode != self.privacy.mode {
            self.privacy.mode = mode;
            self.privacy.edge = None;
            self.privacy_render();
            if mode == Backdrop::Sampled {
                slint::Timer::single_shot(Duration::from_millis(600), || {
                    with(|sh| sh.refresh_backdrop()); // once the app has drawn
                });
            }
        }
        let pr = &self.privacy;
        if mode == Backdrop::Sampled && !pr.sampling && !pr.open && pr.p.value < 0.01 {
            self.privacy_sample();
        }
    }

    /// Grab the app's outermost BAR pixels next to the strip, mirror them across the seam and blur
    /// them (scaled down with area averaging, drawn back up smoothly): no line, no clashing colour.
    pub(super) fn privacy_sample(&mut self) {
        let (sw, sh) = self.size;
        let x = if self.privacy.left { BAR } else { (sw - 2.0 * BAR).max(0.0) };
        let geo = format!("{},0 {}x{}", x as i32, BAR as i32, sh as i32);
        self.privacy.sampling = true;
        std::thread::spawn(move || {
            let img = grim(&["-g", &geo, "-s", "1", "-t", "ppm", "-"]).and_then(|d| {
                let (w, h, px) = parse_ppm(&d)?;
                Some(blur_strip(w, h, px))
            });
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| {
                    sh.privacy.sampling = false;
                    if let Some(px) = img {
                        if sh.privacy.mode == Backdrop::Sampled {
                            sh.privacy.edge = Some(slint::Image::from_rgb8(px));
                            sh.privacy_render();
                        }
                    }
                });
            });
        });
    }
}

/// Mirror horizontally, then average down to 5 x max(8, h/10).
pub(super) fn blur_strip(
    w: usize,
    h: usize,
    px: &[u8],
) -> slint::SharedPixelBuffer<slint::Rgb8Pixel> {
    let (ow, oh) = (5usize, (h / 10).max(8));
    let mut out = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(ow as u32, oh as u32);
    let dst = out.make_mut_slice();
    for oy in 0..oh {
        let (y0, y1) = (oy * h / oh, ((oy + 1) * h / oh).max(oy * h / oh + 1));
        for ox in 0..ow {
            // mirrored: output column 0 (at the seam) comes from the source column next to the seam
            let (sx0, sx1) = (ox * w / ow, ((ox + 1) * w / ow).max(ox * w / ow + 1));
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            for y in y0..y1.min(h) {
                for sx in sx0..sx1.min(w) {
                    let x = w - 1 - sx;
                    let i = (y * w + x) * 3;
                    acc[0] += px[i] as u32;
                    acc[1] += px[i + 1] as u32;
                    acc[2] += px[i + 2] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            dst[oy * ow + ox] = slint::Rgb8Pixel {
                r: (acc[0] / n) as u8,
                g: (acc[1] / n) as u8,
                b: (acc[2] / n) as u8,
            };
        }
    }
    out
}
