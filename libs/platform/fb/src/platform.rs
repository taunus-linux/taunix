//! The Slint platform: event loop, touch dispatch and drawing into the framebuffer.
use crate::fb::{self, Framebuffer};
use crate::shared::{Proxy, Shared};
use crate::touch::{TouchEvent, TouchInput};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{EventLoopProxy, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct FbPlatform {
    start: Instant,
    shared: Arc<Shared>,
    fb: RefCell<Framebuffer>,
    window: Rc<MinimalSoftwareWindow>,
    scale: f32,
}

impl FbPlatform {
    fn dispatch_touch(&self, event: TouchEvent) {
        match event {
            TouchEvent::Down(x, y) => {
                let position = LogicalPosition::new(x, y);
                self.window.dispatch_event(WindowEvent::PointerMoved { position });
                self.window.dispatch_event(WindowEvent::PointerPressed {
                    position,
                    button: PointerEventButton::Left,
                });
            }
            TouchEvent::Move(x, y) => {
                self.window.dispatch_event(WindowEvent::PointerMoved {
                    position: LogicalPosition::new(x, y),
                });
            }
            TouchEvent::Up(x, y) => {
                self.window.dispatch_event(WindowEvent::PointerReleased {
                    position: LogicalPosition::new(x, y),
                    button: PointerEventButton::Left,
                });
                self.window.dispatch_event(WindowEvent::PointerExited);
            }
        }
    }

    fn draw(&self, pixels: &mut [Rgb8Pixel], stride: usize) {
        self.window.draw_if_needed(|renderer| {
            let region = renderer.render(pixels, stride);
            let size = region.bounding_box_size();
            if size.width == 0 || size.height == 0 {
                return;
            }
            let origin = region.bounding_box_origin();
            let rect = (
                origin.x.max(0) as usize,
                origin.y.max(0) as usize,
                size.width as usize,
                size.height as usize,
            );
            self.fb.borrow_mut().present(pixels, rect);
        });
    }

    /// Sleep until a task is queued, touch input arrives or the next timer is due (at most 50 ms).
    fn wait(&self, touch: Option<&TouchInput>) {
        let timeout_ms = match slint::platform::duration_until_next_timer_update() {
            Some(d) => (d.as_millis() as i32).clamp(1, 50),
            None => 50,
        };
        let mut fds = [
            libc::pollfd { fd: self.shared.wake_fd, events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: touch.map_or(-1, TouchInput::fd), events: libc::POLLIN, revents: 0 },
        ];
        let nfds = if fds[1].fd >= 0 { 2 } else { 1 };
        unsafe { libc::poll(fds.as_mut_ptr(), nfds, timeout_ms) };
        if fds[0].revents & libc::POLLIN != 0 {
            self.shared.drain_wake();
        }
    }
}

impl slint::platform::Platform for FbPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy(self.shared.clone())))
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        fb::quiet_console();
        let (lw, lh, panel_w, panel_h, rotation) = {
            let fb = self.fb.borrow();
            let (lw, lh) = fb.logical_size();
            (lw, lh, fb.panel_w, fb.panel_h, fb.rotation)
        };
        // Apply scale and size after the component is attached to the window.
        self.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: self.scale });
        self.window.set_size(PhysicalSize::new(lw as u32, lh as u32));
        let trace = std::env::var_os("TAUNUS_FB_TRACE").is_some();
        let mut touch = TouchInput::open(panel_w, panel_h, rotation, self.scale);
        if touch.is_none() {
            eprintln!("taunus-fb: no touch input device opened");
        }
        let mut pixels = vec![Rgb8Pixel::default(); lw * lh];
        let mut events = Vec::new();
        self.window.request_redraw();

        while !self.shared.quit.load(Ordering::SeqCst) {
            slint::platform::update_timers_and_animations();
            self.shared.run_tasks();
            if let Some(t) = touch.as_mut() {
                events.clear();
                t.poll_events(&mut events);
                for event in events.drain(..) {
                    if trace {
                        eprintln!("taunus-fb: touch {event:?}");
                    }
                    self.dispatch_touch(event);
                }
            }
            self.draw(&mut pixels, lw);
            if self.shared.quit.load(Ordering::SeqCst) {
                break;
            }
            self.wait(touch.as_ref());
        }
        Ok(())
    }
}

/// True when the system has a Linux framebuffer and no DRM (`/dev/dri`), or `TAUNUS_FB=1`.
pub fn available() -> bool {
    if std::env::var_os("TAUNUS_FB").is_some() {
        return Framebuffer::exists();
    }
    !Path::new("/dev/dri").exists() && Framebuffer::exists()
}

/// Install the framebuffer software-rendered platform as Slint's active platform.
pub fn init() -> Result<(), PlatformError> {
    let fb = Framebuffer::open().map_err(PlatformError::Other)?;
    let (lw, lh) = fb.logical_size();
    let requested = std::env::var("TAUNUS_FB_SCALE").ok();
    let scale = requested.as_deref().and_then(parse_scale).unwrap_or_else(|| {
        if let Some(value) = &requested {
            eprintln!("taunus-fb: ignoring TAUNUS_FB_SCALE={value:?}, expected 0.5 to 4");
        }
        (lw as f32 / 1280.0).max(1.0)
    });
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    window.set_size(PhysicalSize::new(lw as u32, lh as u32));
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    let shared = Shared::new()?;
    eprintln!(
        "taunus-fb: {}x{} (panel {}x{}, rot {}°, scale {:.2})",
        lw, lh, fb.panel_w, fb.panel_h, fb.rotation, scale
    );
    slint::platform::set_platform(Box::new(FbPlatform {
        start: Instant::now(),
        shared,
        fb: RefCell::new(fb),
        window,
        scale,
    }))
    .map_err(|e| PlatformError::Other(format!("{e:?}")))
}

fn parse_scale(value: &str) -> Option<f32> {
    value.parse::<f32>().ok().filter(|s| (0.5..=4.0).contains(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_override_is_validated() {
        assert_eq!(parse_scale("0.5"), Some(0.5));
        assert_eq!(parse_scale("4"), Some(4.0));
        for bad in ["", "big", "0.4", "4.1", "NaN", "inf", "-1"] {
            assert_eq!(parse_scale(bad), None, "{bad:?}");
        }
    }
}
