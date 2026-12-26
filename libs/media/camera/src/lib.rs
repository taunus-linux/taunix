//! The viewfinder for apps: `Viewfinder::start` streams the device's camera (the profile's [camera.capture]) on a
//! thread and hands each picture to the UI thread as a slint::Image, for the theme's `CameraView`:
//!
//! ```ignore
//!     let weak = ui.as_weak();
//!     let cam = taunus_camera::Viewfinder::start(move |state, frame| {
//!         if let Some(ui) = weak.upgrade() {
//!             ui.set_camera_state(taunus_camera::view_state!(CameraState, state));
//!             if let Some(f) = frame { ui.set_camera_frame(f); }
//!         }
//!     });
//! ```
//!
//! The camera runs only while the Viewfinder lives: drop it as soon as the picture is not on screen (the privacy
//! indicator shows the camera in use). A closed cover or the camera switch stop the sensor until they open again.
pub mod exposure;
pub mod isp;
pub mod pipeline;
mod switches;
pub mod v4l2;

use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use taunus_device::Capture;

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

/// The theme's CameraState for a State: `view_state!(CameraState, state)` (Slint enums are generated per app).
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

#[derive(Default)]
pub(crate) struct Flags {
    stop: bool,
    cover: bool,
    off: bool,
}
pub(crate) type Shared = (Mutex<Flags>, Condvar);

/// Without frames this long the stream counts as broken.
const STALL: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(3);

type Sink = Arc<dyn Fn(State, Option<Image>) + Send + Sync>;

/// A running camera; stops (and releases the sensor) when dropped.
pub struct Viewfinder {
    shared: Arc<Shared>,
    hwd: Arc<Mutex<Option<std::os::unix::net::UnixStream>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Viewfinder {
    /// `sink` runs on the Slint event loop with every state change and picture (a slow UI skips pictures).
    pub fn start(sink: impl Fn(State, Option<Image>) + Send + Sync + 'static) -> Viewfinder {
        let shared: Arc<Shared> = Arc::default();
        let hwd = Arc::new(Mutex::new(None));
        let capture = taunus_device::get().ok().and_then(|p| p.camera.capture.clone());
        let (sh, h) = (shared.clone(), hwd.clone());
        let sink: Sink = Arc::new(sink);
        let thread = std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                let Some(c) = capture else {
                    return Worker::new(sink).send(State::Missing, None);
                };
                *h.lock().unwrap() = switches::follow(&sh);
                Worker::new(sink).run(&sh, &c);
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
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        // wait for the stream to stop, so the next viewfinder finds the device free
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Worker {
    sink: Sink,
    last: Option<State>,
    /// a picture is on its way to the UI thread
    busy: Arc<AtomicBool>,
}

impl Worker {
    fn new(sink: Sink) -> Worker {
        Worker { sink, last: None, busy: Arc::default() }
    }

    fn send(&mut self, state: State, frame: Option<SharedPixelBuffer<Rgb8Pixel>>) {
        let changed = self.last.as_ref() != Some(&state);
        if !changed && frame.is_none() {
            return;
        }
        if frame.is_some() && self.busy.swap(true, Ordering::AcqRel) && !changed {
            return; // the UI has not shown the last picture yet
        }
        self.last = Some(state.clone());
        let (sink, busy) = (self.sink.clone(), self.busy.clone());
        let _ = slint::invoke_from_event_loop(move || {
            busy.store(false, Ordering::Release);
            sink(state, frame.map(Image::from_rgb8));
        });
    }

    /// Wait until the switches allow the camera; false: stopped.
    fn allowed(&mut self, sh: &Shared) -> bool {
        let mut g = sh.0.lock().unwrap();
        loop {
            if g.stop {
                return false;
            }
            let blocked =
                if g.off { Some(State::Disabled) } else { g.cover.then_some(State::Covered) };
            let Some(st) = blocked else { return true };
            drop(g);
            self.send(st, None);
            g = sh.0.lock().unwrap();
            if g.stop || (!g.off && !g.cover) {
                continue;
            }
            g = sh.1.wait(g).unwrap();
        }
    }

    fn run(&mut self, sh: &Shared, c: &Capture) {
        while self.allowed(sh) {
            self.send(State::Starting, None);
            if let Err(e) = self.stream(sh, c) {
                eprintln!("taunus-camera: {e}");
                self.send(State::Error(e), None);
                let g = sh.0.lock().unwrap();
                let _ = sh.1.wait_timeout_while(g, RETRY, |f| !f.stop);
            }
        }
    }

    /// Stream until stopped or a switch closes.
    fn stream(&mut self, sh: &Shared, c: &Capture) -> Result<(), String> {
        let order = isp::Order::parse(&c.bayer)
            .ok_or_else(|| format!("unknown Bayer order {}", c.bayer))?;
        let packing = isp::Packing::parse(&c.packing)
            .ok_or_else(|| format!("unknown packing {}", c.packing))?;
        let mut isp = isp::Isp::new(
            order,
            packing,
            isp::Turn { rotation: c.rotation, mirror: c.front },
            c.black_level,
        );
        let p = pipeline::open(c)?;
        let range =
            |id| p.sensor.range(id).map(|(lo, hi, def)| (lo, hi, p.sensor.get(id).unwrap_or(def)));
        let mut ae = match (range(v4l2::CID_EXPOSURE), range(v4l2::CID_ANALOGUE_GAIN)) {
            (Some(e), Some(g)) => Some(exposure::Exposure::new(e, g)),
            _ => None,
        };
        let (w, h) = isp.out_size(p.stream.width, p.stream.height);
        let mut seen = Instant::now();
        loop {
            {
                let g = sh.0.lock().unwrap();
                if g.stop || g.cover || g.off {
                    return Ok(());
                }
            }
            let Some(frame) = p.stream.next(100)? else {
                if seen.elapsed() > STALL {
                    return Err("the camera sends no pictures".into());
                }
                continue;
            };
            seen = Instant::now();
            let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
            let (sw, sh_) = (p.stream.width, p.stream.height);
            if frame.data.len() < (p.stream.stride * sh_) as usize {
                continue; // a short (broken) frame
            }
            let stats =
                isp.process(frame.data, p.stream.stride as usize, sw, sh_, buf.make_mut_bytes());
            drop(frame);
            isp.balance(&stats);
            if let Some((e, g)) = ae.as_mut().and_then(|ae| ae.update(&stats, isp.gains)) {
                let _ = p.sensor.set(v4l2::CID_EXPOSURE, e);
                let _ = p.sensor.set(v4l2::CID_ANALOGUE_GAIN, g);
            }
            self.send(State::Live, Some(buf));
        }
    }
}
