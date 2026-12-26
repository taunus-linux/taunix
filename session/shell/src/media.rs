//! Now Playing (ui/nowplaying.slint): a phone plays here over Bluetooth. taunus-castd tells what
//! plays over its socket (session/cast/src/socket.rs); the view opens when playback starts, Close
//! or Back hide it until the next start, and the chip on home opens it again. Its slider is the
//! speaker's level, which castd keeps equal to the phone's. `media test` shows it with made-up
//! content.

use crate::{clamp01, later, with, Shell, HOME_PROJECTED};
use slint::ComponentHandle;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use taunus_core::motion::Spring;

/// How far the bar is pulled up for the view to be the chip.
const PULL: f32 = 600.0;

mod playing;
pub use playing::{clock, starts, Playing};

#[derive(Default)]
pub struct Media {
    now: Option<Playing>,
    told: Option<Instant>,
    conn: Arc<Mutex<Option<UnixStream>>>,
    tick: Option<slint::Timer>,
    test: bool,
    /// the cover file shown
    art: String,
    /// where the view is going (Close, Back and the bar close it)
    pub open: bool,
    /// 0 = the chip, 1 = full screen
    t: Spring,
}

fn socket() -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus-cast.sock")
}

impl Shell {
    pub fn setup_media(&mut self) {
        let h = &self.w.home;
        h.on_np_dismiss(|| later(|sh| sh.media_show(false)));
        h.on_np_reopen(|| later(|sh| sh.media_show(true)));
        h.on_np_control(|what| {
            let what = what.to_string();
            later(move |sh| sh.media_send(serde_json::json!({ "control": what })));
        });
        // the speaker's level; castd copies it to the phone at once
        h.on_np_volume_moved(|v| {
            taunus_core::hw::volume_set(v);
            later(move |sh| sh.media_send(serde_json::json!({ "volume": v })));
        });
        let conn = self.media.conn.clone();
        let spawned =
            std::thread::Builder::new().name("taunus-cast-client".into()).spawn(move || loop {
                if let Ok(s) = UnixStream::connect(socket()) {
                    if let Ok(w) = s.try_clone() {
                        *conn.lock().unwrap() = Some(w);
                    }
                    for line in BufReader::new(s).lines() {
                        let Ok(line) = line else { break };
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
                            continue;
                        };
                        let _ = slint::invoke_from_event_loop(move || {
                            with(|sh| sh.media_event(v));
                        });
                    }
                    *conn.lock().unwrap() = None;
                    let _ = slint::invoke_from_event_loop(|| {
                        with(|sh| sh.media_set(None));
                    });
                }
                std::thread::sleep(Duration::from_secs(2));
            });
        crate::report::check("cast client thread", spawned);
    }

    fn media_send(&self, v: serde_json::Value) {
        if let Some(s) = self.media.conn.lock().unwrap().as_mut() {
            let sent = s.write_all(format!("{v}\n").as_bytes());
            crate::report::check("taunus-castd", sent);
        }
    }

    fn media_event(&mut self, v: serde_json::Value) {
        if let Some(obj) = v.get("phone") {
            self.media.test = false;
            self.media_set(Playing::parse(obj));
        }
        if let Some(level) = v["volume"].as_f64() {
            // the phone moved the one volume: the open view's slider shows it, else the banner
            let level = level as f32;
            self.w.home.set_np_volume(level);
            if !self.media_visible() {
                self.volume_hud(level);
            }
        }
    }

    fn media_volume(&mut self, v: f32) {
        self.w.home.set_np_volume(v);
    }

    /// The speaker's level changed here (volume keys, the device's buttons): the slider and the
    /// phone follow.
    pub fn media_key_volume(&mut self, v: f32) {
        self.media_volume(v);
        if self.media.now.is_some() {
            self.media_send(serde_json::json!({ "volume": v }));
        }
    }

    /// The view is open on screen (the bar closes it, like an app).
    pub fn media_visible(&self) -> bool {
        self.media.open && self.nav.state == taunus_nav::State::Home && !self.lock.locked
    }

    fn media_set(&mut self, p: Option<Playing>) {
        let start = p.as_ref().is_some_and(|p| starts(self.media.now.as_ref(), p));
        let h = self.w.home.clone_strong();
        h.set_np_phone(p.is_some());
        if let Some(p) = &p {
            h.set_np_device(p.device.as_str().into());
            h.set_np_title(p.title.as_str().into());
            h.set_np_artist(p.artist.as_str().into());
            h.set_np_album(p.album.as_str().into());
            h.set_np_playing(p.playing);
            h.set_np_controls(p.controls);
        }
        let art = p.as_ref().map(|p| p.art.clone()).unwrap_or_default();
        if art != self.media.art {
            let img = if art.is_empty() {
                None
            } else {
                slint::Image::load_from_path(std::path::Path::new(&art)).ok()
            };
            h.set_np_art(img.unwrap_or_default());
            self.media.art = art;
        }
        self.media.now = p;
        self.media.told = Some(Instant::now());
        self.media_progress();
        if start {
            self.media_show(true);
        } else if self.media.now.is_none() {
            self.media_show(false);
        }
    }

    pub fn media_show(&mut self, on: bool) {
        let on = on && self.media.now.is_some();
        if on {
            // read off the UI thread: wpctl
            std::thread::spawn(|| {
                let v = taunus_core::hw::volume_get();
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.media_volume(v));
                });
            });
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, Duration::from_millis(500), || {
                with(|sh| sh.media_progress());
            });
            self.media.tick = Some(t);
        } else {
            self.media.tick = None;
        }
        self.media.open = on;
        self.w.home.set_np_open(on);
        self.media_spring(if on { 1.0 } else { 0.0 }, None);
    }

    fn media_spring(&mut self, to: f32, velocity: Option<f32>) {
        self.media.t.to(to, Some(0.42), velocity);
        self.media.t.damping = 0.92;
        self.media.t.eps = 0.002;
        self.animate();
    }

    /// A frame of the grow/shrink; false when it rests.
    pub fn media_step(&mut self, dt: f32) -> bool {
        if self.media.t.settled() {
            if self.media.t.value != self.media.t.target {
                self.media.t.finish();
                self.w.home.set_np_t(self.media.t.value);
            }
            return false;
        }
        self.media.t.step(dt);
        self.w.home.set_np_t(self.media.t.value.clamp(0.0, 1.03));
        true
    }

    /// The bar pulled up `dy` (negative) while the view is open: it shrinks under the finger.
    pub fn media_drag(&mut self, dy: f32) {
        self.media.t.snap(1.0 - clamp01(-dy / PULL), 0.0);
        self.w.home.set_np_t(self.media.t.value);
    }

    /// Let go: far or fast enough, it goes into the chip; else back to full screen.
    pub fn media_release(&mut self, dy: f32, vy: f32, projected: f32, cancelled: bool) {
        let v = vy * 1000.0 / PULL;
        if !cancelled && dy + projected < -HOME_PROJECTED {
            self.media.open = false;
            self.media.tick = None;
            self.w.home.set_np_open(false);
            self.media_spring(0.0, Some(v));
        } else {
            self.media_spring(1.0, Some(v));
        }
    }

    /// The song's bar and times, run on from the last position castd told.
    fn media_progress(&mut self) {
        let h = &self.w.home;
        let Some(p) = &self.media.now else { return };
        let at = p.position_at(self.media.told.map(|t| t.elapsed()).unwrap_or_default());
        if p.duration_ms == 0 {
            h.set_np_progress(-1.0);
            return;
        }
        h.set_np_progress(at as f32 / p.duration_ms as f32);
        h.set_np_elapsed(clock(at).into());
        h.set_np_total(clock(p.duration_ms).into());
    }

    /// `media test [cover file]`: the view with made-up content (its buttons do nothing); `media
    /// off` ends it.
    pub fn media_test(&mut self, arg: &str) {
        if arg == "off" {
            if self.media.test {
                self.media_set(None);
            }
            return;
        }
        self.media.test = true;
        self.media.now = None;
        self.media_set(Some(Playing {
            device: "Test phone".into(),
            title: "A long song title".into(),
            artist: "Some Band".into(),
            album: "The Album".into(),
            duration_ms: 245_000,
            position_ms: 61_000,
            playing: true,
            controls: true,
            // `media test /some/cover.jpg`: with that cover
            art: arg.strip_prefix("test").unwrap_or("").trim().to_string(),
        }));
    }
}
