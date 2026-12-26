//! The camera thread: waits for the switches, streams frames through the ISP, hands them to the UI.
use crate::switches::Shared;
use crate::{exposure::Exposure, isp, pipeline, v4l2, State};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use taunus_device::Capture;

/// Without frames this long the stream counts as broken.
const STALL: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(3);

pub(crate) type Sink = Arc<dyn Fn(State, Option<Image>) + Send + Sync>;

pub(crate) struct Worker {
    sink: Sink,
    last: Option<State>,
    /// a picture is on its way to the UI thread
    busy: Arc<AtomicBool>,
}

impl Worker {
    pub(crate) fn new(sink: Sink) -> Worker {
        Worker { sink, last: None, busy: Arc::default() }
    }

    pub(crate) fn send(&mut self, state: State, frame: Option<SharedPixelBuffer<Rgb8Pixel>>) {
        let changed = self.last.as_ref() != Some(&state);
        if !changed && frame.is_none() {
            return;
        }
        if frame.is_some() && self.busy.swap(true, Ordering::AcqRel) && !changed {
            return; // the UI has not shown the last picture yet
        }
        self.last = Some(state.clone());
        let (sink, busy) = (self.sink.clone(), self.busy.clone());
        // fails only without an event loop (the app is quitting): nobody left to tell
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

    pub(crate) fn run(&mut self, sh: &Shared, c: &Capture) {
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
        let mut isp = new_isp(c)?;
        let p = pipeline::open(c)?;
        let mut ae = auto_exposure(&p.sensor);
        let mut set_failed = false;
        let (sw, sh_) = (p.stream.width, p.stream.height);
        let (w, h) = isp.out_size(sw, sh_);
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
            if frame.data.len() < (p.stream.stride * sh_) as usize {
                continue; // a short (broken) frame
            }
            let stats =
                isp.process(frame.data, p.stream.stride as usize, sw, sh_, buf.make_mut_bytes());
            drop(frame);
            isp.balance(&stats);
            if let Some((e, g)) = ae.as_mut().and_then(|ae| ae.update(&stats, isp.gains)) {
                let set = p
                    .sensor
                    .set(v4l2::CID_EXPOSURE, e)
                    .and_then(|()| p.sensor.set(v4l2::CID_ANALOGUE_GAIN, g));
                // the picture still shows, only too dark or bright: say it once, not every frame
                if let Err(err) = set {
                    if !std::mem::replace(&mut set_failed, true) {
                        eprintln!("taunus-camera: set exposure {e}, gain {g}: {err}");
                    }
                }
            }
            self.send(State::Live, Some(buf));
        }
    }
}

/// The ISP for the profile's sensor format.
fn new_isp(c: &Capture) -> Result<isp::Isp, String> {
    let order =
        isp::Order::parse(&c.bayer).ok_or_else(|| format!("unknown Bayer order {}", c.bayer))?;
    let packing =
        isp::Packing::parse(&c.packing).ok_or_else(|| format!("unknown packing {}", c.packing))?;
    let turn = isp::Turn { rotation: c.rotation, mirror: c.front };
    Ok(isp::Isp::new(order, packing, turn, c.black_level))
}

/// None when the sensor lacks an exposure or gain control.
fn auto_exposure(sensor: &v4l2::Subdev) -> Option<Exposure> {
    let range = |id| sensor.range(id).map(|(lo, hi, def)| (lo, hi, sensor.get(id).unwrap_or(def)));
    Some(Exposure::new(range(v4l2::CID_EXPOSURE)?, range(v4l2::CID_ANALOGUE_GAIN)?))
}
