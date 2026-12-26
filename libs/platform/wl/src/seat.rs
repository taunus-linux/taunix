//! Binding and releasing the seat's touch, pointer and keyboard.
use sctk::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit as sctk;
use wayland_client::protocol::wl_seat;
use wayland_client::{Connection, QueueHandle};

use crate::state::State;

/// Set by [`crate::init_isolated`]: no seat is used.
pub(crate) static NO_INPUT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if NO_INPUT.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if cap == Capability::Touch && self.touch.is_none() {
            self.touch = self
                .seats
                .get_touch(qh, &seat)
                .map_err(|e| eprintln!("taunus-wl: touch: {e}"))
                .ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self
                .seats
                .get_pointer(qh, &seat)
                .map_err(|e| eprintln!("taunus-wl: pointer: {e}"))
                .ok();
        }
        if cap == Capability::Keyboard && self.kbd.kb.is_none() {
            self.kbd.kb = Some(seat.get_keyboard(qh, ()));
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Touch {
            if let Some(t) = self.touch.take() {
                t.release();
            }
        }
        if cap == Capability::Keyboard {
            self.kbd.release();
        }
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}
