//! Touch injection through wlr-virtual-pointer: one virtual finger (press / drag / release at
//! absolute positions). The shell and apps see it as a single touch point.
use crate::seq::Step;
use crate::wl::{millis, Wl};
use std::time::{Duration, Instant};
use wayland_client::protocol::wl_pointer::ButtonState;

const BTN_LEFT: u32 = 0x110;

/// Play a sequence. A finger still down at the end is lifted.
pub fn run(steps: &[Step]) -> Result<(), String> {
    let mut wl = Wl::connect()?;
    let ptr = wl.pointer_manager()?.create_virtual_pointer(Some(&wl.seat), &wl.qh, ());
    wl.roundtrip()?;
    let (w, h) = wl.size;
    let conn = wl.conn.clone();

    let (mut x, mut y, mut down) = (0.0f64, 0.0f64, false);
    let goto = |x: f64, y: f64| {
        ptr.motion_absolute(millis(), x.round().max(0.0) as u32, y.round().max(0.0) as u32, w, h);
        ptr.frame();
    };
    for step in steps {
        match *step {
            Step::Down(px, py) => {
                if down {
                    ptr.button(millis(), BTN_LEFT, ButtonState::Released);
                    ptr.frame();
                }
                (x, y) = (px, py);
                goto(x, y);
                // let the compositor move pointer focus first: a press in the same batch reaches a
                // freshly entered window before its wl_pointer.enter, and the window drops it
                wl.roundtrip()?;
                std::thread::sleep(Duration::from_millis(30));
                ptr.button(millis(), BTN_LEFT, ButtonState::Pressed);
                ptr.frame();
                down = true;
            }
            Step::Move(px, py, ms) => {
                let steps = ((ms / 1000.0 * 60.0) as u32).max(1);
                let (x0, y0, t0) = (x, y, Instant::now());
                for i in 1..=steps {
                    let k = i as f64 / steps as f64;
                    goto(x0 + (px - x0) * k, y0 + (py - y0) * k);
                    let _ = conn.flush();
                    let due = Duration::from_secs_f64(ms / 1000.0 * k);
                    if let Some(left) = due.checked_sub(t0.elapsed()) {
                        std::thread::sleep(left);
                    }
                }
                (x, y) = (px, py);
            }
            Step::Up => {
                if down {
                    ptr.button(millis(), BTN_LEFT, ButtonState::Released);
                    ptr.frame();
                    down = false;
                }
            }
            Step::Wait(ms) => {
                let _ = conn.flush();
                std::thread::sleep(Duration::from_secs_f64(ms.max(0.0) / 1000.0));
            }
        }
    }
    if down {
        ptr.button(millis(), BTN_LEFT, ButtonState::Released);
        ptr.frame();
    }
    ptr.destroy();
    wl.roundtrip()?;
    Ok(())
}
