//! The progress screen of `cargo xtask sync`: `--sync <0-100>` shows it, `--sync done` fills the bar and
//! leaves, `--sync off` leaves at once.
use crate::*;

/// Gone by itself when the computer says nothing more (unplugged, interrupted).
const SILENCE: Duration = Duration::from_secs(90);
/// How long the full bar stays.
const FULL: Duration = Duration::from_millis(900);

impl Shell {
    pub fn sync_screen(&mut self, arg: &str) {
        let (percent, stay) = match arg {
            "done" => (100.0, FULL),
            "off" => return self.sync_hide(),
            n => match n.parse::<f32>() {
                Ok(n) => (n.clamp(0.0, 100.0), SILENCE),
                Err(_) => return,
            },
        };
        self.w.sync.set_fill(percent / 100.0);
        if !self.w.sync.window().is_visible() {
            let _ = self.w.sync.show();
        }
        self.w.sync_timer.start(slint::TimerMode::SingleShot, stay, || {
            with(|sh| sh.sync_hide());
        });
    }

    fn sync_hide(&mut self) {
        self.w.sync_timer.stop();
        let _ = self.w.sync.hide();
        crate::keys::keys_soon();
    }
}
