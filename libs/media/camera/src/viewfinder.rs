//! The public handle: what the viewfinder shows and the thread that lives as long as it does.
use crate::switches::{self, Shared};
use crate::worker::{Sink, Worker};
use slint::Image;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

/// What the viewfinder shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Starting,
    Live,
    /// the lens cover is closed
    Covered,
    /// the microphone/camera switch is off
    Disabled,
    /// the device has no camera apps can use
    Missing,
    Error(String),
}

/// The theme's CameraState for a State: `view_state!(CameraState, state)` (Slint enums are
/// generated per app).
#[macro_export]
macro_rules! view_state {
    ($t:ident, $s:expr) => {
        match $s {
            $crate::State::Starting => $t::Starting,
            $crate::State::Live => $t::Live,
            $crate::State::Covered => $t::Covered,
            $crate::State::Disabled => $t::Disabled,
            $crate::State::Missing => $t::Missing,
            $crate::State::Error(_) => $t::Error,
        }
    };
}

/// A running camera; stops (and releases the sensor) when dropped.
pub struct Viewfinder {
    shared: Arc<Shared>,
    hwd: Arc<Mutex<Option<UnixStream>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Viewfinder {
    /// `sink` runs on the Slint event loop with every state change and picture (a slow UI skips
    /// pictures).
    pub fn start(sink: impl Fn(State, Option<Image>) + Send + Sync + 'static) -> Viewfinder {
        let shared: Arc<Shared> = Arc::default();
        let hwd = Arc::new(Mutex::new(None));
        let capture = match taunus_device::get() {
            Ok(p) => p.camera.capture.clone(),
            Err(e) => {
                eprintln!("taunus-camera: device profile: {e}");
                None
            }
        };
        let (sh, h) = (shared.clone(), hwd.clone());
        let sink: Sink = Arc::new(sink);
        let worker_sink = sink.clone();
        let thread = std::thread::Builder::new().name("camera".into()).spawn(move || {
            let Some(c) = capture else {
                return Worker::new(worker_sink).send(State::Missing, None);
            };
            *h.lock().unwrap() = switches::follow(&sh);
            Worker::new(worker_sink).run(&sh, &c);
        });
        let thread = thread
            .map_err(|e| {
                eprintln!("taunus-camera: thread: {e}");
                Worker::new(sink).send(State::Error(format!("thread: {e}")), None);
            })
            .ok();
        Viewfinder { shared, hwd, thread }
    }
}

impl Drop for Viewfinder {
    fn drop(&mut self) {
        self.shared.0.lock().unwrap().stop = true;
        self.shared.1.notify_all();
        if let Some(s) = self.hwd.lock().unwrap().take() {
            // fails only when the other end is already gone
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        // wait for the stream to stop, so the next viewfinder finds the device free
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
