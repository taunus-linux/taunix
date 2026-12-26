//! The hardware keys and switches (taunus-hwd), and what each does.
use crate::{with, Shell};
use slint::ComponentHandle;
use std::time::Duration;
use taunus_i18n::t;
use taunus_nav::State;

/// What taunus-hwd reported, already turned into what the banner shows.
pub enum HwEvent {
    Volume(f32),
    Mute(bool),
    /// the mute switch's position at start (no banner)
    MuteState(bool),
    Cover(bool),
    /// both volume keys pressed together
    Screenshot,
    /// side/power button pressed
    Power,
}

impl Shell {
    pub(crate) fn hw_event(&mut self, ev: HwEvent) {
        if matches!(ev, HwEvent::Power) {
            if self.nav.state == State::Off {
                self.screen_on();
            } else {
                self.screen_off();
            }
            return;
        }
        if let HwEvent::Mute(on) | HwEvent::MuteState(on) = ev {
            self.privacy.muted = on;
            self.privacy_apply();
        }
        if self.nav.state == State::Off || matches!(ev, HwEvent::MuteState(_)) {
            return;
        }
        let ic = self.w.hud.global::<crate::Icon>();
        match ev {
            HwEvent::Volume(v) => {
                self.media_key_volume(v);
                // Settings in front on its Sound page: its slider moves instead of the banner
                let settings_front = self.nav.state == State::App
                    && self.front().is_some_and(|id| {
                        self.tops.get(&id).is_some_and(|t| t.app_id == taunus_core::SETTINGS_APP_ID)
                    });
                if settings_front {
                    std::thread::spawn(move || {
                        if !taunus_core::settings_ipc::send_volume(v) {
                            let _ = slint::invoke_from_event_loop(move || {
                                with(|sh| sh.volume_hud(v));
                            });
                        }
                    });
                } else {
                    self.volume_hud(v);
                }
            }
            HwEvent::Mute(on) => {
                let t =
                    if on { t!("overlays.mic-camera-off") } else { t!("overlays.mic-camera-on") };
                self.hud_show(
                    if on { ic.get_visibility_off() } else { ic.get_mic() },
                    &t,
                    "",
                    None,
                );
            }
            HwEvent::MuteState(_) | HwEvent::Power => {}
            HwEvent::Screenshot => self.screenshot(false),
            HwEvent::Cover(closed) => {
                let t =
                    if closed { t!("overlays.cover-closed") } else { t!("overlays.cover-open") };
                self.hud_show(
                    if closed { ic.get_visibility_off() } else { ic.get_videocam() },
                    &t,
                    "",
                    None,
                );
            }
        }
    }
}

/// The device's volume buttons, mute switch and camera cover, from taunus-hwd (root reads the keys;
/// the session has no access to /dev/input). On a thread: the volume is changed there too (wpctl
/// takes a moment).
pub fn start_hwkeys() {
    use std::io::BufRead;
    use taunus_system::hwd::{Event, State as HwState, SOCKET};
    let spawned = std::thread::Builder::new().name("taunus-hwkeys".into()).spawn(move || {
        let send = |e: HwEvent| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| sh.hw_event(e));
            });
        };
        let mut said = false;
        loop {
            let s = match std::os::unix::net::UnixStream::connect(SOCKET) {
                Ok(s) => s,
                Err(e) => {
                    if !said {
                        eprintln!(
                            "taunus-shell: {SOCKET}: {e} \
                             (volume/mute/cover banner off until it is there)"
                        );
                        said = true;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            };
            said = false;
            for line in std::io::BufReader::new(s).lines().map_while(Result::ok) {
                if let Some(st) = HwState::parse(&line) {
                    if let Some(on) = st.mute {
                        send(HwEvent::MuteState(on));
                    }
                    continue;
                }
                match Event::parse(&line) {
                    Some(Event::Volume(up)) => {
                        send(HwEvent::Volume(crate::syskeys::volume_step(up)))
                    }
                    Some(Event::Mute(on)) => send(HwEvent::Mute(on)),
                    Some(Event::Cover(c)) => send(HwEvent::Cover(c)),
                    Some(Event::Screenshot) => send(HwEvent::Screenshot),
                    Some(Event::Power) => send(HwEvent::Power),
                    None => {}
                }
            }
            // taunus-hwd restarted: connect again
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    crate::report::check("hardware key thread", spawned);
}
