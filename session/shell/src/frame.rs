//! The frame loop: one timer steps every spring while anything moves.
use crate::*;

impl Shell {
    pub fn animate(&mut self) {
        if !self.anim.running() {
            self.last_frame = Some(Instant::now());
            self.anim.start(slint::TimerMode::Repeated, Duration::from_millis(16), || {
                with(|sh| sh.frame());
            });
        }
    }

    pub(super) fn frame(&mut self) {
        let now = Instant::now();
        let dt = if self.animations {
            self.last_frame.map(|t| (now - t).as_secs_f32()).unwrap_or(0.016).clamp(0.001, 0.05)
        } else {
            2.0
        };
        self.last_frame = Some(now);
        let mut busy = false;
        busy |= self.stage_step(dt);
        busy |= self.pill_step(dt);
        busy |= self.media_step(dt);
        busy |= self.kbd_step(dt);
        busy |= self.hud_step(dt);
        busy |= self.privacy_step(dt);
        busy |= self.aod_step(dt);
        busy |= self.launch_step(dt);
        if !busy {
            self.anim.stop();
        }
    }
}
