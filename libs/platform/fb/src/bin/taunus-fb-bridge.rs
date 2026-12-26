//! taunus-fb-bridge: mirrors a headless Wayland compositor (labwc with WLR_BACKENDS=headless,
//! WLR_RENDERER=pixman) to /dev/fb0 via wlr-screencopy and forwards evdev touch via wlr-virtual-pointer.
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};
use taunus_fb::fb::{self, Framebuffer};
use taunus_fb::touch::{TouchEvent, TouchInput};
use wayland_client::protocol::{wl_buffer, wl_output, wl_registry, wl_seat, wl_shm, wl_shm_pool};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

const BTN_LEFT: u32 = 0x110;

struct ShmBuf {
    _fd: OwnedFd,
    map: *mut u8,
    len: usize,
    _pool: wl_shm_pool::WlShmPool,
    buffer: wl_buffer::WlBuffer,
    width: u32,
    height: u32,
    stride: u32,
    format: wl_shm::Format,
    bgr: bool,
}

impl ShmBuf {
    fn new(
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<State>,
        width: u32,
        height: u32,
        stride: u32,
        format: wl_shm::Format,
        bgr: bool,
    ) -> Option<Self> {
        let len = (stride as usize).checked_mul(height as usize)?;
        let raw = unsafe {
            libc::syscall(libc::SYS_memfd_create, c"taunus-fb".as_ptr(), libc::MFD_CLOEXEC) as i32
        };
        if raw < 0 {
            return None;
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) } != 0 {
            return None;
        }
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if map == libc::MAP_FAILED {
            return None;
        }
        let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
        let buffer =
            pool.create_buffer(0, width as i32, height as i32, stride as i32, format, qh, ());
        Some(Self {
            _fd: fd,
            map: map as *mut u8,
            len,
            _pool: pool,
            buffer,
            width,
            height,
            stride,
            format,
            bgr,
        })
    }

    fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.map, self.len) }
    }
}

impl Drop for ShmBuf {
    fn drop(&mut self) {
        self.buffer.destroy();
        self._pool.destroy();
        unsafe { libc::munmap(self.map as *mut libc::c_void, self.len) };
    }
}

struct State {
    shm: Option<wl_shm::WlShm>,
    output: Option<wl_output::WlOutput>,
    seat: Option<wl_seat::WlSeat>,
    screencopy: Option<ZwlrScreencopyManagerV1>,
    vptr_mgr: Option<ZwlrVirtualPointerManagerV1>,
    vptr: Option<ZwlrVirtualPointerV1>,
    fb: Framebuffer,
    buf: Option<ShmBuf>,
    pending_fmt: Option<(u32, u32, u32, wl_shm::Format, bool)>,
    frame: Option<ZwlrScreencopyFrameV1>,
    first_frame: bool,
    need_capture: bool,
}

impl State {
    fn start_capture(&mut self, qh: &QueueHandle<Self>) {
        let (Some(mgr), Some(out)) = (self.screencopy.as_ref(), self.output.as_ref()) else {
            return;
        };
        self.pending_fmt = None;
        self.frame = Some(mgr.capture_output(0, out, qh, ()));
        self.need_capture = false;
    }

    fn issue_copy(&mut self, frame: &ZwlrScreencopyFrameV1, qh: &QueueHandle<Self>) {
        let Some((w, h, stride, fmt, bgr)) = self.pending_fmt else { return };
        let reuse = self.buf.as_ref().is_some_and(|b| {
            b.width == w && b.height == h && b.stride == stride && b.format == fmt
        });
        if !reuse {
            if let Some(shm) = self.shm.as_ref() {
                self.buf = ShmBuf::new(shm, qh, w, h, stride, fmt, bgr);
            }
        }
        if let Some(b) = self.buf.as_ref() {
            if self.first_frame {
                frame.copy(&b.buffer);
            } else {
                frame.copy_with_damage(&b.buffer);
            }
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        s: &mut Self,
        reg: &wl_registry::WlRegistry,
        ev: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = ev {
            match interface.as_str() {
                "wl_shm" => s.shm = Some(reg.bind(name, version.min(1), qh, ())),
                "wl_output" if s.output.is_none() => {
                    s.output = Some(reg.bind(name, version.min(3), qh, ()))
                }
                "wl_seat" if s.seat.is_none() => {
                    s.seat = Some(reg.bind(name, version.min(5), qh, ()))
                }
                "zwlr_screencopy_manager_v1" => {
                    s.screencopy = Some(reg.bind(name, version.min(3), qh, ()))
                }
                "zwlr_virtual_pointer_manager_v1" => {
                    s.vptr_mgr = Some(reg.bind(name, version.min(2), qh, ()))
                }
                _ => {}
            }
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for State {
    fn event(
        s: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        ev: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match ev {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format: WEnum::Value(fmt),
                width,
                height,
                stride,
            } => {
                let bgr = match fmt {
                    wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888 => Some(true),
                    wl_shm::Format::Abgr8888 | wl_shm::Format::Xbgr8888 => Some(false),
                    _ => None,
                };
                if let Some(bgr) = bgr {
                    s.pending_fmt = Some((width, height, stride, fmt, bgr));
                }
            }
            zwlr_screencopy_frame_v1::Event::BufferDone => s.issue_copy(frame, qh),
            zwlr_screencopy_frame_v1::Event::Ready { .. } => {
                if let Some(b) = s.buf.as_ref() {
                    s.fb.present_shm(
                        b.as_slice(),
                        b.width as usize,
                        b.height as usize,
                        b.stride as usize,
                        b.bgr,
                    );
                }
                s.first_frame = false;
                frame.destroy();
                s.frame = None;
                s.need_capture = true;
            }
            zwlr_screencopy_frame_v1::Event::Failed => {
                frame.destroy();
                s.frame = None;
                s.first_frame = true;
                s.need_capture = true;
            }
            _ => {}
        }
    }
}

wayland_client::delegate_noop!(State: ignore wl_shm::WlShm);
wayland_client::delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
wayland_client::delegate_noop!(State: ignore wl_buffer::WlBuffer);
wayland_client::delegate_noop!(State: ignore wl_output::WlOutput);
wayland_client::delegate_noop!(State: ignore wl_seat::WlSeat);
wayland_client::delegate_noop!(State: ignore ZwlrScreencopyManagerV1);
wayland_client::delegate_noop!(State: ignore ZwlrVirtualPointerManagerV1);
wayland_client::delegate_noop!(State: ignore ZwlrVirtualPointerV1);

fn main() {
    fb::quiet_console();
    let fb = Framebuffer::open().unwrap_or_else(|e| {
        eprintln!("taunus-fb-bridge: {e}");
        std::process::exit(1);
    });
    let (lw, lh) = fb.logical_size();
    let mut touch = TouchInput::open(fb.panel_w, fb.panel_h, fb.rotation, 1.0);
    if touch.is_none() {
        eprintln!("taunus-fb-bridge: no touch device opened");
    }
    let conn = (0..150)
        .find_map(|_| {
            Connection::connect_to_env().ok().or_else(|| {
                std::thread::sleep(Duration::from_millis(100));
                None
            })
        })
        .unwrap_or_else(|| {
            eprintln!("taunus-fb-bridge: could not connect to Wayland compositor");
            std::process::exit(1);
        });
    let mut queue = conn.new_event_queue::<State>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State {
        shm: None,
        output: None,
        seat: None,
        screencopy: None,
        vptr_mgr: None,
        vptr: None,
        fb,
        buf: None,
        pending_fmt: None,
        frame: None,
        first_frame: true,
        need_capture: true,
    };
    let _ = queue.roundtrip(&mut state);
    if let (Some(mgr), Some(seat)) = (state.vptr_mgr.as_ref(), state.seat.as_ref()) {
        state.vptr = Some(mgr.create_virtual_pointer(Some(seat), &qh, ()));
    }
    eprintln!("taunus-fb-bridge: running ({lw}x{lh}, vptr={})", state.vptr.is_some());
    let start = Instant::now();
    let mut events = Vec::new();
    let wl_fd = conn.as_fd().as_raw_fd();
    loop {
        if state.need_capture && state.frame.is_none() {
            state.start_capture(&qh);
        }
        let _ = queue.flush();
        if let Some(guard) = queue.prepare_read() {
            let mut fds = [
                libc::pollfd { fd: wl_fd, events: libc::POLLIN, revents: 0 },
                libc::pollfd {
                    fd: touch.as_ref().map_or(-1, TouchInput::fd),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let nfds = if fds[1].fd >= 0 { 2 } else { 1 };
            unsafe { libc::poll(fds.as_mut_ptr(), nfds, 50) };
            if fds[0].revents & libc::POLLIN != 0 {
                if guard.read().is_err() {
                    break;
                }
            } else {
                drop(guard);
            }
        }
        if queue.dispatch_pending(&mut state).is_err() {
            break;
        }
        if let (Some(t), Some(ptr)) = (touch.as_mut(), state.vptr.as_ref()) {
            events.clear();
            t.poll_events(&mut events);
            let ms = start.elapsed().as_millis() as u32;
            for ev in events.drain(..) {
                match ev {
                    TouchEvent::Down(x, y) => {
                        ptr.motion_absolute(
                            ms,
                            x.max(0.0) as u32,
                            y.max(0.0) as u32,
                            lw as u32,
                            lh as u32,
                        );
                        ptr.frame();
                        let _ = queue.flush();
                        // Let the compositor deliver wl_pointer.enter before the press.
                        std::thread::sleep(Duration::from_millis(15));
                        ptr.button(
                            start.elapsed().as_millis() as u32,
                            BTN_LEFT,
                            wayland_client::protocol::wl_pointer::ButtonState::Pressed,
                        );
                        ptr.frame();
                        let _ = queue.flush();
                    }
                    TouchEvent::Move(x, y) => {
                        ptr.motion_absolute(
                            ms,
                            x.max(0.0) as u32,
                            y.max(0.0) as u32,
                            lw as u32,
                            lh as u32,
                        );
                        ptr.frame();
                        let _ = queue.flush();
                    }
                    TouchEvent::Up(x, y) => {
                        ptr.motion_absolute(
                            ms,
                            x.max(0.0) as u32,
                            y.max(0.0) as u32,
                            lw as u32,
                            lh as u32,
                        );
                        ptr.frame();
                        ptr.button(
                            ms,
                            BTN_LEFT,
                            wayland_client::protocol::wl_pointer::ButtonState::Released,
                        );
                        ptr.frame();
                        let _ = queue.flush();
                    }
                }
            }
        }
    }
}
