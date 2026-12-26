//! The screen for a ringing alarm or timer (taunus-clockd).
use crate::*;
use taunus_core::time::strftime;

impl Shell {
    // ---- alarm / timer ringing (taunus-clockd)
    pub(super) fn ring_show(&mut self, arg: &str) {
        let v: serde_json::Value = serde_json::from_str(arg).unwrap_or_default();
        let timer = v["kind"] == "timer";
        let label = v["label"].as_str().unwrap_or("");
        let title = if timer {
            t!("shell.time-up")
        } else if label.is_empty() {
            t!("shell.alarm")
        } else {
            label.to_string()
        };
        eprintln!("taunus-shell: ringing: {title}");
        self.w.ring.set_heading(title.into());
        self.w.ring.set_can_snooze(!timer);
        self.w.ring.set_time(strftime("%H:%M").into());
        if self.nav.state == State::Off {
            self.screen_on();
        }
        let _ = self.w.ring.show();
        crate::keys::keys_soon();
        raise(self.w.ring.window());
        // the system bar stays visible above it
        self.raise_privacy_soon();
    }

    pub fn ring_hide(&mut self) {
        let _ = self.w.ring.hide();
        crate::keys::keys_soon();
    }

    pub(super) fn ring_answer(&mut self, what: &str) {
        self.ring_hide();
        let what = what.to_string();
        std::thread::spawn(move || {
            use std::io::Write;
            let socket = taunus_core::paths::runtime_dir().join("taunus-clockd.sock");
            let sent = std::os::unix::net::UnixStream::connect(socket).and_then(|mut s| {
                s.write_all(format!("{}\n", serde_json::json!({ "ring": what })).as_bytes())
            });
            crate::report::check("answering the alarm", sent);
        });
    }
}
