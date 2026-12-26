//! taunus-fb-bridge: mirrors a headless Wayland compositor (labwc with WLR_BACKENDS=headless,
//! WLR_RENDERER=pixman) to /dev/fb0 via wlr-screencopy and forwards evdev touch via
//! wlr-virtual-pointer.

mod capture;
mod pointer;
mod shm;

use capture::State;
use pointer::Pointer;
use std::os::fd::{AsFd, AsRawFd};
use std::time::{Duration, Instant};
use taunus_fb::fb::{self, Framebuffer};
use taunus_fb::touch::TouchInput;
use wayland_client::Connection;

/// Retries while the compositor is still starting (15 s in total).
fn connect() -> Option<Connection> {
    (0..150).find_map(|_| {
        Connection::connect_to_env().ok().or_else(|| {
            std::thread::sleep(Duration::from_millis(100));
            None
        })
    })
}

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
    let conn = connect().unwrap_or_else(|| {
        eprintln!("taunus-fb-bridge: could not connect to Wayland compositor");
        std::process::exit(1);
    });
    let mut queue = conn.new_event_queue::<State>();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::new(fb);
    if let Err(e) = queue.roundtrip(&mut state) {
        eprintln!("taunus-fb-bridge: initial roundtrip failed: {e}");
    }
    if state.screencopy.is_none() || state.output.is_none() {
        eprintln!("taunus-fb-bridge: compositor offers no screencopy output, nothing to mirror");
    }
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
        // A failed flush also fails the next dispatch, which is logged.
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
                if let Err(e) = guard.read() {
                    eprintln!("taunus-fb-bridge: Wayland read failed: {e}");
                    break;
                }
            } else {
                drop(guard);
            }
        }
        if let Err(e) = queue.dispatch_pending(&mut state) {
            eprintln!("taunus-fb-bridge: Wayland dispatch failed: {e}");
            break;
        }
        if let (Some(t), Some(device)) = (touch.as_mut(), state.vptr.as_ref()) {
            events.clear();
            t.poll_events(&mut events);
            let pointer = Pointer { device, conn: &conn, size: (lw as u32, lh as u32), start };
            let ms = start.elapsed().as_millis() as u32;
            for event in events.drain(..) {
                pointer.forward(event, ms);
            }
        }
    }
}
