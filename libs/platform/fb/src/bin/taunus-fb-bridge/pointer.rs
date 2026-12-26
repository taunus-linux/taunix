//! Replays touch events on the compositor's virtual pointer.
use std::time::{Duration, Instant};
use taunus_fb::touch::TouchEvent;
use wayland_client::protocol::wl_pointer::ButtonState;
use wayland_client::Connection;
use wayland_protocols_wlr::virtual_pointer::v1::client as virtual_pointer;

const BTN_LEFT: u32 = 0x110;

pub struct Pointer<'a> {
    pub device: &'a virtual_pointer::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
    pub conn: &'a Connection,
    /// Output size the pointer coordinates refer to.
    pub size: (u32, u32),
    /// Origin of the event timestamps.
    pub start: Instant,
}

impl Pointer<'_> {
    /// `ms` is the timestamp of the batch of touch events this one was read in.
    pub fn forward(&self, event: TouchEvent, ms: u32) {
        match event {
            TouchEvent::Down(x, y) => {
                self.move_to(ms, x, y);
                self.flush();
                // Let the compositor deliver wl_pointer.enter before the press.
                std::thread::sleep(Duration::from_millis(15));
                let now = self.start.elapsed().as_millis() as u32;
                self.button(now, ButtonState::Pressed);
            }
            TouchEvent::Move(x, y) => self.move_to(ms, x, y),
            TouchEvent::Up(x, y) => {
                self.move_to(ms, x, y);
                self.button(ms, ButtonState::Released);
            }
        }
        self.flush();
    }

    fn move_to(&self, ms: u32, x: f32, y: f32) {
        let (w, h) = self.size;
        self.device.motion_absolute(ms, x.max(0.0) as u32, y.max(0.0) as u32, w, h);
        self.device.frame();
    }

    fn button(&self, ms: u32, state: ButtonState) {
        self.device.button(ms, BTN_LEFT, state);
        self.device.frame();
    }

    /// A failure here also fails the next dispatch, which ends the main loop and is logged there.
    fn flush(&self) {
        let _ = self.conn.flush();
    }
}
