//! Thumbnails for Recents: `grim -T <window>` captures one window without any overlay, at the
//! screen's full resolution (the launch animation grows it to the whole screen: half of it looked
//! blurred).
use crate::capture::{grim, parse_ppm};
use crate::*;

impl Shell {
    pub fn snapshot_front(&mut self) {
        if self.nav.under == State::App {
            if let Some(h) = self.front() {
                self.capture(h);
            }
        }
    }

    pub(super) fn capture(&mut self, h: ObjectId) {
        let Some(t) = self.tops.get(&h) else { return };
        let Some(ident) = self.proto.as_ref().and_then(|p| p.ident_for(&t.app_id, &t.title)) else {
            return;
        };
        if !self.thumb_busy.insert(h.clone()) {
            return;
        }
        self.thumb_time.insert(h.clone(), Instant::now());
        std::thread::spawn(move || {
            let px = grim(&["-T", &ident, "-t", "ppm", "-"]).and_then(|d| {
                let (w, hh, px) = parse_ppm(&d)?;
                Some(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(
                    px, w as u32, hh as u32,
                ))
            });
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| {
                    sh.thumb_busy.remove(&h);
                    if let Some(px) = px {
                        if sh.tops.contains_key(&h) {
                            sh.thumbs.insert(h, slint::Image::from_rgb8(px));
                            sh.stage_render();
                        }
                    }
                });
            });
        });
    }

    /// Once a second: keep the front app's thumbnail fresh.
    pub(super) fn refresh_thumbs(&mut self) {
        if self.nav.state != State::App {
            return;
        }
        let Some(h) = self.front() else { return };
        let now = Instant::now();
        if self.thumb_front.as_ref().map(|(f, _)| f) != Some(&h) {
            self.thumb_front = Some((h.clone(), now));
        }
        let since = self.thumb_front.as_ref().map(|(_, t)| now - *t).unwrap_or_default();
        let age = self.thumb_time.get(&h).map(|t| now - *t).unwrap_or(Duration::MAX);
        let every = if self.thumbs.contains_key(&h) { 25 } else { 4 };
        if since > Duration::from_millis(1500) && age > Duration::from_secs(every) {
            self.capture(h);
        }
    }
}
