//! Wayland state: binds the globals and copies each screen frame to the framebuffer.
use crate::shm::ShmBuf;
use taunus_fb::fb::Framebuffer;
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

pub struct State {
    pub shm: Option<wl_shm::WlShm>,
    pub output: Option<wl_output::WlOutput>,
    pub seat: Option<wl_seat::WlSeat>,
    pub screencopy: Option<ZwlrScreencopyManagerV1>,
    pub vptr_mgr: Option<ZwlrVirtualPointerManagerV1>,
    pub vptr: Option<ZwlrVirtualPointerV1>,
    pub fb: Framebuffer,
    pub buf: Option<ShmBuf>,
    pub pending_fmt: Option<(u32, u32, u32, wl_shm::Format, bool)>,
    pub frame: Option<ZwlrScreencopyFrameV1>,
    pub first_frame: bool,
    pub need_capture: bool,
}

impl State {
    pub fn new(fb: Framebuffer) -> Self {
        Self {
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
        }
    }

    pub fn start_capture(&mut self, qh: &QueueHandle<Self>) {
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
                self.buf = ShmBuf::new(shm, qh, w, h, stride, fmt, bgr)
                    .map_err(|e| eprintln!("taunus-fb-bridge: no {w}x{h} capture buffer: {e}"))
                    .ok();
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
                match bgr {
                    Some(bgr) => s.pending_fmt = Some((width, height, stride, fmt, bgr)),
                    None => eprintln!("taunus-fb-bridge: unsupported capture format {fmt:?}"),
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
