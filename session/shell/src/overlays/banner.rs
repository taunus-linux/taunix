//! The info banner from the top.
use crate::{with, Shell};
use slint::ComponentHandle;
use std::time::Duration;
use taunus_core::motion::Spring;
use taunus_core::settings::Settings;
use taunus_i18n::t;

pub struct Hud {
    p: Spring,
    timer: Option<slint::Timer>,
}

impl Hud {
    pub fn new() -> Hud {
        Hud { p: Spring::new(0.0, 0.34, 0.9, 0.002), timer: None }
    }
}

impl Shell {
    // ---- banner
    pub fn hud_show(&mut self, icon: slint::Image, title: &str, sub: &str, level: Option<f32>) {
        let ui = &self.w.hud;
        ui.set_hicon(icon);
        ui.set_htitle(title.into());
        ui.set_sub(sub.into());
        ui.set_level(level.unwrap_or(-1.0));
        if !ui.window().is_visible() {
            let _ = ui.show();
            crate::input(ui.window(), Some(&[]));
            self.raise_privacy_soon();
        }
        self.hud.p.to(1.0, None, None);
        let t = slint::Timer::default();
        t.start(
            slint::TimerMode::SingleShot,
            Duration::from_secs(Settings::load().hud_seconds() as u64),
            || {
                with(|sh| {
                    sh.hud.p.to(0.0, None, None);
                    sh.animate();
                });
            },
        );
        self.hud.timer = Some(t);
        self.animate();
    }

    pub fn hud_step(&mut self, dt: f32) -> bool {
        let p = &mut self.hud.p;
        if p.settled() {
            if p.target == 0.0 && self.w.hud.window().is_visible() {
                let _ = self.w.hud.hide();
            }
            return false;
        }
        p.step(dt);
        self.w.hud.set_p(p.value);
        true
    }

    pub(crate) fn volume_hud(&mut self, v: f32) {
        let ic = self.w.hud.global::<crate::Icon>();
        let icon = if v <= 0.0 {
            ic.get_volume_off()
        } else if v < 0.5 {
            ic.get_volume_down()
        } else {
            ic.get_volume_up()
        };
        self.hud_show(icon, &t!("overlays.volume"), &format!("{}%", (v * 100.0).round()), Some(v));
    }
}
