//! Slint software-rendered platform for Linux framebuffer (`/dev/fb0`) + `evdev` touch.
//!
//! Used on devices without DRM/KMS (no `/dev/dri`), reading rotation and touch device name
//! from `/usr/share/taunus/device.toml` via `taunus-device`.
pub mod fb;
pub mod touch;

use fb::Framebuffer;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{EventLoopProxy, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use touch::{TouchEvent, TouchInput};

type Task = Box<dyn FnOnce() + Send>;

struct Shared {
    wake_fd: i32,
    tasks: Mutex<VecDeque<Task>>,
    quit: AtomicBool,
}

impl Shared {
    fn new() -> Result<Arc<Self>, PlatformError> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd < 0 {
            return Err(PlatformError::Other("eventfd failed".into()));
        }
        Ok(Arc::new(Self {
            wake_fd: fd,
            tasks: Mutex::new(VecDeque::new()),
            quit: AtomicBool::new(false),
        }))
    }

    fn wake(&self) {
        let one: u64 = 1;
        unsafe { libc::write(self.wake_fd, &one as *const u64 as *const libc::c_void, 8) };
    }

    fn drain_wake(&self) {
        let mut buf: u64 = 0;
        unsafe { libc::read(self.wake_fd, &mut buf as *mut u64 as *mut libc::c_void, 8) };
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe { libc::close(self.wake_fd) };
    }
}

struct Proxy(Arc<Shared>);

impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.0.quit.store(true, Ordering::SeqCst);
        self.0.wake();
        Ok(())
    }

    fn invoke_from_event_loop(&self, event: Task) -> Result<(), slint::EventLoopError> {
        self.0.tasks.lock().unwrap().push_back(event);
        self.0.wake();
        Ok(())
    }
}

struct FbPlatform {
    start: Instant,
    shared: Arc<Shared>,
    fb: RefCell<Framebuffer>,
    window: Rc<MinimalSoftwareWindow>,
    scale: f32,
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
            loop {
                let task = self.shared.tasks.lock().unwrap().pop_front();
                match task {
                    Some(f) => f(),
                    None => break,
                }
            }
            if let Some(t) = touch.as_mut() {
                events.clear();
                t.poll_events(&mut events);
                for ev in events.drain(..) {
                    if trace {
                        eprintln!("taunus-fb: touch {ev:?}");
                    }
                    match ev {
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
            }
            self.window.draw_if_needed(|renderer| {
                let region = renderer.render(&mut pixels, lw);
                let sz = region.bounding_box_size();
                if sz.width > 0 && sz.height > 0 {
                    let orig = region.bounding_box_origin();
                    let rect = (
                        orig.x.max(0) as usize,
                        orig.y.max(0) as usize,
                        sz.width as usize,
                        sz.height as usize,
                    );
                    self.fb.borrow_mut().present(&pixels, rect);
                }
            });
            if self.shared.quit.load(Ordering::SeqCst) {
                break;
            }
            let timeout_ms = match slint::platform::duration_until_next_timer_update() {
                Some(d) => (d.as_millis() as i32).clamp(1, 50),
                None => 50,
            };
            let mut fds = [
                libc::pollfd { fd: self.shared.wake_fd, events: libc::POLLIN, revents: 0 },
                libc::pollfd {
                    fd: touch.as_ref().map_or(-1, TouchInput::fd),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let nfds = if fds[1].fd >= 0 { 2 } else { 1 };
            unsafe { libc::poll(fds.as_mut_ptr(), nfds, timeout_ms) };
            if fds[0].revents & libc::POLLIN != 0 {
                self.shared.drain_wake();
            }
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
    let scale = std::env::var("TAUNUS_FB_SCALE")
        .ok()
        .and_then(|s| s.parse::<f32>().ok())
        .filter(|s| *s >= 0.5 && *s <= 4.0)
        .unwrap_or_else(|| (lw as f32 / 1280.0).max(1.0));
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
