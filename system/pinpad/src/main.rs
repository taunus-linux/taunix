//! taunus-pinpad: the passcode window (set, change, remove). taunus-authd starts it as its own user and is the only
//! one that checks codes and stores the passcode; the user's programs, Settings included, can only ask authd to open
//! this window. What is typed comes from the touchscreen and remote straight from their input devices, which authd
//! opened and grabbed and handed over: the compositor's input is switched off here (taunus_wl::init_isolated),
//! so no other program can tap or type for the person. The window is drawn through the compositor, as every other.
//!
//!   taunus-pinpad --kind on|change|off --link FD --touch FD --keys FD[,FD...] [--feed FD]
//! Exit status: 0 the passcode was changed, 1 nothing was.
taunus_i18n::load!();
slint::include_modules!();

mod evdev;
mod flow;
mod link;
mod touch;

use evdev::{Input, Key};
use flow::{Flow, Kind, Outcome};
use slint::{ComponentHandle, LogicalPosition};
use std::cell::{Cell, RefCell};
use std::os::fd::RawFd;
use std::rc::Rc;
use taunus_core::authd::Status;
use taunus_i18n::t;

struct App {
    ui: PinpadWindow,
    flow: RefCell<Flow>,
    link: RefCell<link::Link>,
    known: Cell<Option<Status>>,
    /// the result is on screen; the program ends soon
    done: Cell<bool>,
    /// where the finger was last (a release has no position)
    last: Cell<Option<LogicalPosition>>,
    timer: slint::Timer,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

impl App {
    fn current_length(&self) -> Option<usize> {
        self.known.get().and_then(|s| s.length()).filter(|n| *n > 0)
    }

    fn render(&self) {
        let (f, ui) = (self.flow.borrow(), &self.ui);
        ui.set_heading(f.title().into());
        ui.set_prompt(f.prompt().into());
        ui.set_message(f.message.as_str().into());
        ui.set_length(f.auto_length(self.current_length()).unwrap_or(0) as i32);
        ui.set_filled(f.entry.len() as i32);
    }

    fn digit(&self, d: &str) {
        if self.done.get() {
            return;
        }
        let code = self.flow.borrow_mut().digit(d, self.current_length());
        match code {
            Some(code) => self.complete(code),
            None => self.render(),
        }
    }

    fn back(&self) {
        if !self.done.get() {
            self.flow.borrow_mut().back();
            self.render();
        }
    }

    fn submit(&self) {
        let code = if self.done.get() { None } else { self.flow.borrow_mut().submit() };
        if let Some(code) = code {
            self.complete(code);
        }
    }

    /// A code is complete: advance the flow; when it is finished, authd stores the result.
    fn complete(&self, code: String) {
        let wait = RefCell::new(None);
        let check = |c: &str| match self.link.borrow_mut().check(c).as_str() {
            "ok" => true,
            a if a.starts_with("wait ") => {
                *wait.borrow_mut() = Some(wait_message(a));
                false
            }
            _ => false,
        };
        let out = self.flow.borrow_mut().accept(&code, check);
        if let Some(m) = wait.into_inner() {
            self.flow.borrow_mut().message = m;
        }
        match out {
            Outcome::Next => self.render(),
            Outcome::Finished(new, msg) => {
                let reply =
                    self.link.borrow_mut().set(self.flow.borrow().current(), new.as_deref());
                let (text, status) = match reply.as_str() {
                    "ok" => (
                        if msg == "Passcode removed" {
                            t!("passcode.removed")
                        } else {
                            t!("passcode.set")
                        },
                        0,
                    ),
                    "wrong" => (t!("security.not-saved"), 1),
                    w if w.starts_with("wait ") => (wait_message(w), 1),
                    _ => (t!("security.could-not-save"), 1),
                };
                self.known.set(self.link.borrow_mut().status());
                self.finish(&text, status);
            }
        }
    }

    /// Show the result, then end.
    fn finish(&self, text: &str, status: i32) {
        self.done.set(true);
        self.ui.set_done(true);
        self.ui.set_message(text.into());
        self.ui.set_filled(0);
        self.timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(1800),
            move || std::process::exit(status),
        );
    }

    fn key(&self, k: Key) {
        match k {
            Key::Digit(d) => self.digit(&d.to_string()),
            Key::Back => self.back(),
            Key::Enter => self.submit(),
            Key::Cancel => std::process::exit(1),
        }
    }

    fn pointer(&self, i: Input) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let w = self.ui.window();
        let size = w.size().to_logical(w.scale_factor());
        let at = |x: f32, y: f32| LogicalPosition::new(x * size.width, y * size.height);
        match i {
            Input::Down(x, y) | Input::Move(x, y) => {
                let position = at(x, y);
                self.last.set(Some(position));
                w.dispatch_event(if matches!(i, Input::Down(..)) {
                    WindowEvent::PointerPressed { position, button: PointerEventButton::Left }
                } else {
                    WindowEvent::PointerMoved { position }
                });
            }
            Input::Up => {
                let position = self.last.take().unwrap_or_default();
                w.dispatch_event(WindowEvent::PointerReleased {
                    position,
                    button: PointerEventButton::Left,
                });
                w.dispatch_event(WindowEvent::PointerExited);
            }
            Input::Key(_) => {}
        }
    }
}

fn wait_message(answer: &str) -> String {
    let secs: u64 = answer.trim_start_matches("wait ").trim().parse().unwrap_or(30);
    t!("security.too-many", secs.max(1))
}

struct Args {
    kind: Kind,
    link: RawFd,
    touch: Option<RawFd>,
    keys: Vec<RawFd>,
    /// the phone's keys, from authd, a word a line
    feed: Option<RawFd>,
}

fn args() -> Option<Args> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |name: &str| a.iter().position(|x| x == name).and_then(|i| a.get(i + 1));
    let kind = match get("--kind")?.as_str() {
        "on" => Kind::On,
        "off" => Kind::Off,
        "change" => Kind::Change,
        _ => return None,
    };
    let fds = |v: Option<&String>| -> Vec<RawFd> {
        v.map(|s| s.split(',').filter_map(|f| f.parse().ok()).collect()).unwrap_or_default()
    };
    Some(Args {
        kind,
        link: get("--link")?.parse().ok()?,
        touch: fds(get("--touch")).first().copied(),
        keys: fds(get("--keys")),
        feed: get("--feed").and_then(|f| f.parse().ok()),
    })
}

fn main() {
    let Some(args) = args() else {
        eprintln!(
            "usage: taunus-pinpad --kind on|change|off --link FD [--touch FD] [--keys FD,FD]"
        );
        std::process::exit(2);
    };
    // nobody reads this program's memory
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    if let Err(e) = run(args) {
        eprintln!("taunus-pinpad: {e}");
        std::process::exit(1);
    }
}

fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    // no touch, pointer or keys from the compositor, and none reaches the window anyway: empty input region
    taunus_wl::init_isolated()?;
    let spec = taunus_wl::LayerSpec { namespace: "taunus-pinpad", ..Default::default() };
    let ui = taunus_wl::with_layer(spec, PinpadWindow::new)?;
    if let Some(l) = taunus_wl::layer(ui.window()) {
        l.set_input_region(Some(&[]));
    }
    let mut link = unsafe { link::Link::from_fd(args.link) };
    let known = link.status();
    let app = Rc::new(App {
        ui: ui.clone_strong(),
        flow: RefCell::new(Flow::start(args.kind)),
        link: RefCell::new(link),
        known: Cell::new(known),
        done: Cell::new(false),
        last: Cell::new(None),
        timer: slint::Timer::default(),
    });
    let a = app.clone();
    ui.on_digit(move |d| a.digit(&d));
    let a = app.clone();
    ui.on_back(move || a.back());
    let a = app.clone();
    ui.on_submit(move || a.submit());
    ui.on_cancel(|| std::process::exit(1));
    app.render();
    APP.with(|s| *s.borrow_mut() = Some(app));
    ui.show()?;
    // it ends by itself: authd's limit dies with authd, and a window that never appears (no EGL as this user)
    // would leave the touchscreen taken
    slint::Timer::single_shot(std::time::Duration::from_secs(300), || std::process::exit(1));
    let layer = taunus_wl::layer(ui.window());
    slint::Timer::single_shot(std::time::Duration::from_secs(5), move || {
        if !layer.is_some_and(|l| l.drawn()) {
            eprintln!("taunus-pinpad: the window did not appear");
            std::process::exit(1);
        }
    });

    // the touchscreen's mapping comes from the device profile (rotation, calibration) and the controller's ranges
    let touch = args.touch.and_then(|fd| {
        let profile = taunus_device::get().ok()?;
        let (x, y) = evdev::touch_axes(fd)?;
        let map = touch::TouchMap {
            x,
            y,
            calibration: profile.touch.as_ref().and_then(|t| t.calibration),
            rotation: profile.display.rotation,
        };
        Some((fd, evdev::Touch::new(map)))
    });
    if let Some(fd) = args.feed {
        std::thread::spawn(move || {
            use std::io::BufRead;
            let feed = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
            for word in std::io::BufReader::new(feed).lines().map_while(Result::ok) {
                if let Some(k) = evdev::key_of_word(&word) {
                    let _ = slint::invoke_from_event_loop(move || {
                        APP.with(|s| s.borrow().as_ref().map(|app| app.key(k)))
                            .map(|_| ())
                            .unwrap_or(())
                    });
                }
            }
        });
    }
    let keys = args.keys;
    std::thread::spawn(move || {
        evdev::run(touch, keys, |i| {
            let _ = slint::invoke_from_event_loop(move || {
                APP.with(|s| {
                    if let Some(app) = s.borrow().as_ref() {
                        match i {
                            Input::Key(k) => app.key(k),
                            p => app.pointer(p),
                        }
                    }
                })
            });
        });
        // the devices are gone: nothing can be typed
        std::process::exit(1);
    });
    slint::run_event_loop()?;
    Ok(())
}
