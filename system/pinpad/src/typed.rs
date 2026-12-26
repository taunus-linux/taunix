//! What is typed, brought from the input devices and the phone's feed to the window: each source is
//! read on its own thread and handled on the event loop.
use crate::evdev::{self, Input};
use crate::{touch, App, APP};
use std::io::BufRead;
use std::os::fd::{FromRawFd, RawFd};

/// Start reading. The program ends when the input devices are gone.
pub fn listen(touch: Option<RawFd>, keys: Vec<RawFd>, feed: Option<RawFd>) {
    let touch = touch.and_then(touch_device);
    if let Some(fd) = feed {
        std::thread::spawn(move || read_feed(fd));
    }
    std::thread::spawn(move || {
        evdev::run(touch, keys, |i| {
            on_app(move |app| match i {
                Input::Key(k) => app.key(k),
                p => app.pointer(p),
            });
        });
        // the devices are gone: nothing can be typed
        eprintln!("taunus-pinpad: the input devices are gone");
        std::process::exit(1);
    });
}

/// The touchscreen's mapping comes from the device profile (rotation, calibration) and the
/// controller's ranges. Without either, touch stays off and keys still work.
fn touch_device(fd: RawFd) -> Option<(RawFd, evdev::Touch)> {
    let profile = taunus_device::get()
        .inspect_err(|e| eprintln!("taunus-pinpad: no touch, device profile: {e}"))
        .ok()?;
    let Some((x, y)) = evdev::touch_axes(fd) else {
        eprintln!("taunus-pinpad: no touch, the touchscreen's axes cannot be read");
        return None;
    };
    let map = touch::TouchMap {
        x,
        y,
        calibration: profile.touch.as_ref().and_then(|t| t.calibration),
        rotation: profile.display.rotation,
    };
    Some((fd, evdev::Touch::new(map)))
}

/// The phone's keys, a word a line.
fn read_feed(fd: RawFd) {
    // SAFETY: `fd` is the open descriptor authd passed, used nowhere else
    let feed = unsafe { std::fs::File::from_raw_fd(fd) };
    let lines = std::io::BufReader::new(feed).lines().map_while(|line| {
        line.inspect_err(|e| eprintln!("taunus-pinpad: the phone's keys: {e}")).ok()
    });
    for word in lines {
        if let Some(k) = evdev::key_of_word(&word) {
            on_app(move |app| app.key(k));
        }
    }
}

/// Run `f` with the app on the event loop.
fn on_app(f: impl FnOnce(&App) + Send + 'static) {
    // an error means the event loop is gone: the program is ending
    let _ = slint::invoke_from_event_loop(move || {
        APP.with(|s| {
            if let Some(app) = s.borrow().as_ref() {
                f(app);
            }
        })
    });
}
