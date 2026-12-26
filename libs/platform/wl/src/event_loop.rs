//! The event loop: render what is due, dispatch Wayland events, sleep on the socket and eventfd.
use std::ffi::c_void;
use std::os::fd::AsRawFd;
use std::time::Duration;

use slint::PlatformError;
use wayland_client::backend::WaylandError;
use wayland_client::EventQueue;

use crate::platform::{Shared, WlPlatform};
use crate::state::State;

fn wayland_error(e: &dyn std::fmt::Display) -> PlatformError {
    PlatformError::Other(format!("wayland: {e}"))
}

/// Draw every window that is due; `true` = one wants another frame.
fn render_due(sh: &Shared) -> bool {
    let mut want_frame = false;
    for w in sh.windows() {
        if let Some(t) = w.frame_pending.get() {
            if t.elapsed() > Duration::from_millis(250) {
                w.frame_pending.set(None); // compositor skipped the callback (hidden surface)
            }
        }
        if w.visible.get() && w.configured.get() && w.needs_redraw.get() {
            if w.frame_pending.get().is_none() {
                w.needs_redraw.set(false);
                w.render();
            }
            want_frame = true;
        }
    }
    want_frame
}

fn poll_timeout_ms(want_frame: bool) -> i32 {
    if want_frame {
        return 250;
    }
    match slint::platform::duration_until_next_timer_update() {
        Some(d) => d.as_millis().min(i32::MAX as u128) as i32,
        None => -1,
    }
}

/// Sleep until the compositor sends something, another thread pokes, or the timeout; read it.
fn wait_for_events(
    queue: &EventQueue<State>,
    wake: i32,
    timeout_ms: i32,
) -> Result<(), PlatformError> {
    let Some(guard) = queue.prepare_read() else { return Ok(()) };
    let fd = guard.connection_fd().as_raw_fd();
    let mut fds = [
        libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: wake, events: libc::POLLIN, revents: 0 },
    ];
    let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout_ms) };
    if n < 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            eprintln!("taunus-wl: poll: {e}");
        }
    }
    if n > 0 && fds[0].revents & libc::POLLIN != 0 {
        if let Err(e) = guard.read() {
            let would_block = matches!(
                e,
                WaylandError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock
            );
            if !would_block {
                return Err(wayland_error(&e));
            }
        }
    } else {
        drop(guard);
    }
    if n > 0 && fds[1].revents & libc::POLLIN != 0 {
        let mut buf = 0u64;
        unsafe { libc::read(wake, &mut buf as *mut u64 as *mut c_void, 8) };
    }
    Ok(())
}

impl WlPlatform {
    /// Runs until a [`slint::platform::EventLoopProxy`] asks to quit.
    pub(crate) fn run(&self) -> Result<(), PlatformError> {
        let sh = self.shared.clone();
        let mut queue = self.queue.borrow_mut();
        sh.quit.store(false, std::sync::atomic::Ordering::SeqCst);
        loop {
            slint::platform::update_timers_and_animations();
            let want_frame = render_due(&sh);
            queue.flush().map_err(|e| wayland_error(&e))?;
            queue.dispatch_pending(&mut self.state.borrow_mut()).map_err(|e| wayland_error(&e))?;
            wait_for_events(&queue, sh.wake, poll_timeout_ms(want_frame))?;
            queue.dispatch_pending(&mut self.state.borrow_mut()).map_err(|e| wayland_error(&e))?;
            let calls: Vec<_> = std::mem::take(&mut *sh.calls.lock().unwrap());
            for c in calls {
                c();
            }
            if sh.quit.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(());
            }
        }
    }
}
