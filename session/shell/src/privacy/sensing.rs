//! What is in use: sensors, developer mode, a connected phone.
use super::FLASH_FOR;
use crate::{with, Shell};
use std::time::{Duration, Instant};
use taunus_core::settings::Settings;
use taunus_privacy::{Sensors, State as Sense};

impl Shell {
    pub fn privacy_set_sim(&mut self, spec: &str) {
        self.privacy.sim = if spec.is_empty() || spec == "off" {
            None
        } else {
            Some(spec.split(',').map(String::from).collect())
        };
        self.privacy_apply();
    }

    pub(super) fn privacy_sensed(&mut self, s: Sense) {
        self.privacy.sensed = s;
        self.privacy_apply();
    }

    pub fn privacy_set_phone(&mut self, on: bool) {
        self.privacy.phone = on;
        if on {
            self.privacy.flash_until = Some(Instant::now() + FLASH_FOR);
            slint::Timer::single_shot(FLASH_FOR + Duration::from_millis(50), || {
                with(|sh| sh.privacy_render());
            });
        }
        self.privacy_render();
    }

    pub fn privacy_read_dev(&mut self) {
        self.privacy.dev = Settings::load().developer();
        self.privacy_render();
    }

    pub fn privacy_apply(&mut self) {
        let pr = &mut self.privacy;
        let now = match &pr.sim {
            Some(v) => Sense {
                mic: v.iter().any(|k| k == "mic"),
                camera: v.iter().any(|k| k == "camera"),
                location: v.iter().any(|k| k == "location"),
            },
            None => {
                let mut s = pr.sensed;
                s.mic = (s.mic || pr.voice_mic) && !pr.muted;
                s.camera &= !pr.muted;
                s
            }
        };
        let dev = Settings::load().developer();
        if now != pr.active || dev != pr.dev {
            let started = (now.mic && !pr.active.mic)
                || (now.camera && !pr.active.camera)
                || (now.location && !pr.active.location)
                || (dev && !pr.dev);
            pr.active = now;
            pr.dev = dev;
            if started {
                pr.flash_until = Some(Instant::now() + FLASH_FOR);
                slint::Timer::single_shot(FLASH_FOR + Duration::from_millis(50), || {
                    with(|sh| sh.privacy_render());
                });
            }
            self.privacy_render();
        }
    }
}

/// Sensors are polled on a thread once a second (GeoClue goes over D-Bus).
pub fn start_sensors() {
    let spawned = std::thread::Builder::new().name("taunus-sensors".into()).spawn(|| {
        let mut sensors = Sensors::default();
        let mut last = None;
        loop {
            let s = sensors.read();
            if last != Some(s) {
                last = Some(s);
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.privacy_sensed(s));
                });
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    crate::report::check("sensor thread", spawned);
}
