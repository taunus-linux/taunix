//! One web page: the [`WebView`] handle, its events and controls.
mod engine;
mod input;
mod upload;

use crate::compositor::{self, Cmd, Out};
use crate::normalize;
use slint::Image;
use smithay::reexports::calloop::channel::Sender;
use std::cell::{Cell, RefCell};
use std::process::{Child, ChildStdin};
use std::rc::Rc;

/// What happens on the page (delivered on the Slint thread).
#[derive(Clone)]
pub enum Event {
    Frame(Image),
    Url(String),
    Title(String),
    Progress(f32),
    Loading(bool),
    History {
        back: bool,
        forward: bool,
    },
    /// a text field has focus (raise the keyboard) or lost it
    Editing(bool),
    /// a page could not load
    Error(String),
    /// the engine could not start at all
    Fatal(String),
}

type Handler = Rc<dyn Fn(&Event)>;

struct Inner {
    id: u64,
    cmd: Sender<Cmd>,
    socket: String,
    engine: RefCell<Option<(Child, ChildStdin)>>,
    handlers: RefCell<Vec<Handler>>,
    size: Cell<(i32, i32)>,
    pressed: Cell<bool>,
    /// modifier keys held (evdev codes), so ctrl+c is a key combo and not text
    mods: RefCell<Vec<u32>>,
    url: RefCell<String>,
    zoom: Cell<f64>,
    /// logins are neither read from nor saved to the browser's cookie file
    private: bool,
}

/// One web page. Cheap to clone (all clones are the same page). The engine goes away with the last
/// clone.
#[derive(Clone)]
pub struct WebView(Rc<Inner>);

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some((mut c, stdin)) = self.engine.borrow_mut().take() {
            // end of input: the engine saves its cookies and quits; killed only if it does not
            // within a second
            drop(stdin);
            std::thread::spawn(move || {
                for _ in 0..20 {
                    if !matches!(c.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                let _ = c.kill();
                let _ = c.wait();
            });
        }
        let _ = self.cmd.send(Cmd::Quit);
    }
}

thread_local! {
    /// pages of this (Slint) thread by id: events from other threads find their page here
    static VIEWS: RefCell<Vec<(u64, std::rc::Weak<Inner>)>> = const { RefCell::new(Vec::new()) };
}

fn post(id: u64, ev: Event) {
    let inner =
        VIEWS.with(|v| v.borrow().iter().find(|(i, _)| *i == id).and_then(|(_, w)| w.upgrade()));
    let Some(inner) = inner else { return };
    let hs: Vec<Handler> = inner.handlers.borrow().clone();
    for h in hs {
        h(&ev);
    }
}

/// From another thread: `ev` is made on the Slint thread (an Event may hold an Image, which stays
/// there).
fn post_from_thread(id: u64, ev: impl FnOnce() -> Event + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || post(id, ev()));
}

impl WebView {
    /// Starts the engine with `url` (or a blank page for ""). Must run on the Slint thread.
    pub fn new(url: &str) -> Result<WebView, String> {
        Self::open(url, false)
    }

    /// Like [`WebView::new`], but a private session: it starts logged out, and what the page logs
    /// in to is forgotten when the view goes (for signing in to something on behalf of a program,
    /// not the browser).
    pub fn new_private(url: &str) -> Result<WebView, String> {
        Self::open(url, true)
    }

    fn open(url: &str, private: bool) -> Result<WebView, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let size = (800, 600);
        let shown: std::sync::Arc<std::sync::Mutex<Option<Sender<Cmd>>>> = Default::default();
        let shown2 = shown.clone();
        let (socket, cmd) = compositor::spawn(size, move |o| match o {
            Out::Frame(buf) => {
                let ack = shown2.lock().unwrap().clone();
                let _ = slint::invoke_from_event_loop(move || {
                    post(id, Event::Frame(Image::from_rgba8_premultiplied(buf)));
                    if let Some(a) = ack {
                        let _ = a.send(Cmd::Shown);
                    }
                });
            }
            Out::Editing(e) => post_from_thread(id, move || Event::Editing(e)),
        })
        .map_err(|e| format!("compositor: {e}"))?;
        *shown.lock().unwrap() = Some(cmd.clone());

        let inner = Rc::new(Inner {
            id,
            cmd,
            socket,
            engine: RefCell::new(None),
            handlers: RefCell::new(vec![]),
            size: Cell::new(size),
            pressed: Cell::new(false),
            mods: RefCell::new(vec![]),
            url: RefCell::new(url.to_string()),
            zoom: Cell::new(1.0),
            private,
        });
        VIEWS.with(|v| {
            let mut v = v.borrow_mut();
            v.retain(|(_, w)| w.strong_count() > 0);
            v.push((id, Rc::downgrade(&inner)));
        });
        let view = WebView(inner);
        view.start_engine()?;
        Ok(view)
    }

    /// Calls `f` for everything that happens on the page (several handlers may be added).
    pub fn on_event(&self, f: impl Fn(&Event) + 'static) {
        self.0.handlers.borrow_mut().push(Rc::new(f));
    }

    /// Opens `url`. Plain words search the web; "example.com" becomes https://example.com.
    pub fn load(&self, input: &str) {
        let url = normalize(input);
        *self.0.url.borrow_mut() = url.clone();
        if self.alive() {
            self.send(serde_json::json!({ "load": url }));
        } else {
            self.restart();
        }
    }

    pub fn back(&self) {
        self.send(serde_json::json!({ "back": 1 }));
    }
    pub fn forward(&self) {
        self.send(serde_json::json!({ "forward": 1 }));
    }
    /// Reloads; also brings the engine back if it went away.
    pub fn reload(&self) {
        if self.alive() {
            self.send(serde_json::json!({ "reload": 1 }));
        } else {
            self.restart();
        }
    }
    pub fn stop(&self) {
        self.send(serde_json::json!({ "stop": 1 }));
    }
    /// Page zoom (1.0 = 100 %), e.g. from the system text size.
    pub fn set_zoom(&self, z: f64) {
        self.0.zoom.set(z);
        self.send(serde_json::json!({ "zoom": z }));
    }
}
