//! taunus-browser: web pages inside Slint apps.
//!
//! [`WebView`] starts a nested Wayland compositor ([`compositor`]) and the engine process `taunus-webview`
//! (GTK4 + WebKitGTK) as its only client. The engine's window becomes a Slint image; input goes back to it.
//! The Slint side is `ui/webview.slint` (`WebView` element + `WebPage` global); [`bind!`] wires the two.
taunus_i18n::load!();
pub mod compositor;
pub mod engine_env;

use compositor::{Cmd, Out, Phase};
use slint::Image;
use smithay::reexports::calloop::channel::Sender;
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;

/// The `ui` directory with `webview.slint`, for an embedding app's build.rs:
/// `taunus_theme::build::compile_with("ui/app.slint", &[("browser", taunus_browser::SLINT_DIR)])`
mod cursor;
mod upload;
pub use cursor::Cursor;

pub const SLINT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/ui");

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

/// One web page. Cheap to clone (all clones are the same page). The engine goes away with the last clone.
#[derive(Clone)]
pub struct WebView(Rc<Inner>);

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some((mut c, stdin)) = self.engine.borrow_mut().take() {
            // end of input: the engine saves its cookies and quits; killed only if it does not within a second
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

/// `taunus-webview` next to our own program (cargo builds, /usr/local/bin), else from PATH.
fn engine_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("taunus-webview")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| "taunus-webview".into())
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

/// From another thread: `ev` is made on the Slint thread (an Event may hold an Image, which stays there).
fn post_from_thread(id: u64, ev: impl FnOnce() -> Event + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || post(id, ev()));
}

impl WebView {
    /// Starts the engine with `url` (or a blank page for ""). Must run on the Slint thread.
    pub fn new(url: &str) -> Result<WebView, String> {
        Self::open(url, false)
    }

    /// Like [`WebView::new`], but a private session: it starts logged out, and what the page logs in to is
    /// forgotten when the view goes (for signing in to something on behalf of a program, not the browser).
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

    fn start_engine(&self) -> Result<(), String> {
        let id = self.0.id;
        let mut c = Command::new(engine_path());
        let url = self.0.url.borrow().clone();
        if !url.is_empty() {
            c.arg(&url);
        }
        // only what the engine accepts (it would start itself over without the rest)
        c.env_clear().envs(std::env::vars_os().filter(|(k, _)| engine_env::keep(k)));
        c.env("WAYLAND_DISPLAY", &self.0.socket)
            .env("GDK_BACKEND", "wayland")
            // software drawing into shared memory: our compositor takes wl_shm buffers only
            .env("GSK_RENDERER", "cairo")
            .env("GDK_DISABLE", "gl,vulkan,dmabuf,offload")
            .env("GTK_A11Y", "none")
            .env("NO_AT_BRIDGE", "1")
            .envs(self.0.private.then_some(("TAUNUS_WEBVIEW_PRIVATE", "1")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // the engine goes with us, also when we crash or get killed
        unsafe {
            use std::os::unix::process::CommandExt;
            c.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = c.spawn().map_err(|e| format!("taunus-webview: {e}"))?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                if v["choose"].is_object() {
                    upload::ask(id, v["choose"]["multiple"] == true);
                    continue;
                }
                post_from_thread(id, move || {
                    if let Some(u) = v["url"].as_str() {
                        Event::Url(u.into())
                    } else if let Some(t) = v["title"].as_str() {
                        Event::Title(t.into())
                    } else if let Some(p) = v["progress"].as_f64() {
                        Event::Progress(p as f32)
                    } else if let Some(l) = v["loading"].as_bool() {
                        Event::Loading(l)
                    } else if let Some(h) = v["history"].as_array() {
                        Event::History { back: h[0] == true, forward: h[1] == true }
                    } else if let Some(e) = v["error"].as_str() {
                        Event::Error(e.into())
                    } else if let Some(e) = v["fatal"].as_str() {
                        Event::Fatal(e.into())
                    } else {
                        Event::Error(String::new())
                    }
                });
            }
        });
        *self.0.engine.borrow_mut() = Some((child, stdin));
        if self.0.zoom.get() != 1.0 {
            self.send(serde_json::json!({ "zoom": self.0.zoom.get() }));
        }
        Ok(())
    }

    /// Calls `f` for everything that happens on the page (several handlers may be added).
    pub fn on_event(&self, f: impl Fn(&Event) + 'static) {
        self.0.handlers.borrow_mut().push(Rc::new(f));
    }

    fn send(&self, v: serde_json::Value) {
        let mut e = self.0.engine.borrow_mut();
        let dead = match e.as_mut() {
            Some((c, stdin)) => {
                c.try_wait().ok().flatten().is_some() || writeln!(stdin, "{v}").is_err()
            }
            None => true,
        };
        if dead {
            *e = None;
        }
    }

    fn alive(&self) -> bool {
        self.0
            .engine
            .borrow_mut()
            .as_mut()
            .is_some_and(|(c, _)| c.try_wait().ok().flatten().is_none())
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

    fn restart(&self) {
        if let Some((mut c, _)) = self.0.engine.borrow_mut().take() {
            let _ = c.kill();
            std::thread::spawn(move || c.wait());
        }
        if let Err(e) = self.start_engine() {
            post(self.0.id, Event::Fatal(e));
        }
    }

    // ---- input (from the WebView element)

    pub fn resize(&self, w: f32, h: f32) {
        let s = (w.round() as i32, h.round() as i32);
        if s != self.0.size.get() && s.0 > 0 && s.1 > 0 {
            self.0.size.set(s);
            let _ = self.0.cmd.send(Cmd::Resize(s.0, s.1));
        }
    }

    /// kind: 0 down, 1 up, 2 drag, 3 cancel, 4 hover; button: 0 left/finger, 1 right, 2 middle
    pub fn pointer(&self, kind: i32, button: i32, x: f32, y: f32) {
        let (x, y) = (x as f64, y as f64);
        let c = &self.0.cmd;
        if button != 0 && (kind == 0 || kind == 1) {
            let _ = c.send(Cmd::Button(if button == 1 { 0x111 } else { 0x112 }, kind == 0, x, y));
            return;
        }
        let _ = match kind {
            0 => {
                self.0.pressed.set(true);
                c.send(Cmd::Touch(Phase::Down, x, y))
            }
            1 => {
                self.0.pressed.set(false);
                c.send(Cmd::Touch(Phase::Up, x, y))
            }
            2 if self.0.pressed.get() => c.send(Cmd::Touch(Phase::Move, x, y)),
            3 => {
                self.0.pressed.set(false);
                c.send(Cmd::Touch(Phase::Cancel, x, y))
            }
            _ => c.send(Cmd::Hover(x, y)),
        };
    }

    pub fn scroll(&self, x: f32, y: f32, dx: f32, dy: f32) {
        let _ = self.0.cmd.send(Cmd::Scroll(x as f64, y as f64, dx as f64, dy as f64));
    }

    /// A key from Slint (`KeyEvent.text`).
    pub fn key(&self, text: &str, pressed: bool) {
        if let Some(code) = special_key(text) {
            let mut m = self.0.mods.borrow_mut();
            if matches!(code, 29 | 97 | 56 | 125 | 126) {
                m.retain(|c| *c != code);
                if pressed {
                    m.push(code);
                }
            }
            let _ = self.0.cmd.send(Cmd::Key(code, pressed));
            return;
        }
        if !pressed || text.is_empty() {
            return;
        }
        let combo = !self.0.mods.borrow().is_empty();
        if combo {
            // ctrl/alt held: key presses, not text (ctrl+c, ctrl+l, …)
            for ch in text.chars() {
                if let Some((code, _)) = taunus_kbd::keys_for(ch.to_ascii_lowercase()) {
                    let _ = self.0.cmd.send(Cmd::Key(code, true));
                    let _ = self.0.cmd.send(Cmd::Key(code, false));
                }
            }
        } else {
            let _ = self.0.cmd.send(Cmd::Text(text.to_string()));
        }
    }

    /// Text from an input method.
    pub fn text(&self, text: &str) {
        let _ = self.0.cmd.send(Cmd::Text(text.to_string()));
    }
}

/// Slint's key text for non-printing keys → evdev code.
fn special_key(t: &str) -> Option<u32> {
    Some(match t {
        "\u{8}" => 14,
        "\t" => 15,
        "\n" | "\r" => 28,
        "\u{1b}" => 1,
        "\u{7f}" => 111,
        "\u{10}" => 42,
        "\u{15}" => 54,
        "\u{11}" => 29,
        "\u{16}" => 97,
        "\u{12}" => 56,
        "\u{13}" => 100,
        "\u{17}" => 125,
        "\u{18}" => 126,
        "\u{F700}" => 103,
        "\u{F701}" => 108,
        "\u{F702}" => 105,
        "\u{F703}" => 106,
        "\u{F727}" => 110,
        "\u{F729}" => 102,
        "\u{F72B}" => 107,
        "\u{F72C}" => 104,
        "\u{F72D}" => 109,
        _ => return None,
    })
}

/// What the address bar means: a URL, a host, or words to search for.
pub fn normalize(input: &str) -> String {
    let t = input.trim();
    if t.is_empty() {
        return "about:blank".into();
    }
    let has_scheme =
        ["http://", "https://", "about:", "file://", "data:"].iter().any(|s| t.starts_with(s));
    if has_scheme {
        return t.to_string();
    }
    let hostish =
        !t.contains(' ') && (t.contains('.') || t.starts_with("localhost")) && !t.ends_with('.');
    if hostish {
        return format!("https://{t}");
    }
    let q: String = t
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://duckduckgo.com/?q={q}")
}

/// Wires a [`WebView`] to the `WebPage` global and `WebView` element of a Slint window (one per window).
/// `$ui` is the window (a ComponentHandle), `$view` the WebView. The app's .slint must export `WebPage`.
#[macro_export]
macro_rules! bind {
    ($ui:expr, $view:expr) => {{
        use slint::ComponentHandle as _;
        let view: $crate::WebView = ($view).clone();
        let weak = $ui.as_weak();
        let cursor = $crate::Cursor::new(view.clone(), move |x, y| {
            if let Some(ui) = weak.upgrade() {
                let p = ui.global::<WebPage>();
                p.set_cursor_x(x);
                p.set_cursor_y(y);
            }
        });
        let weak = $ui.as_weak();
        let c = cursor.clone();
        view.on_event(move |ev| {
            let Some(ui) = weak.upgrade() else { return };
            let p = ui.global::<WebPage>();
            match ev {
                $crate::Event::Frame(img) => {
                    p.set_frame(img.clone());
                    c.frame();
                }
                $crate::Event::Url(u) => p.set_url(u.as_str().into()),
                $crate::Event::Title(t) => p.set_title(t.as_str().into()),
                $crate::Event::Progress(x) => p.set_progress(*x),
                $crate::Event::Loading(l) => {
                    p.set_loading(*l);
                    if *l {
                        p.set_error("".into());
                    }
                }
                $crate::Event::History { back, forward } => {
                    p.set_can_back(*back);
                    c.history(*back);
                    p.set_can_forward(*forward);
                }
                $crate::Event::Editing(e) => p.set_editing(*e),
                $crate::Event::Error(e) | $crate::Event::Fatal(e) => p.set_error(e.as_str().into()),
            }
        });
        let p = $ui.global::<WebPage>();
        let v = view.clone();
        p.on_load(move |u| v.load(&u));
        let v = view.clone();
        p.on_back(move || v.back());
        let v = view.clone();
        p.on_forward(move || v.forward());
        let v = view.clone();
        p.on_reload(move || v.reload());
        let v = view.clone();
        p.on_stop(move || v.stop());
        let v = view.clone();
        p.on_pointer(move |k, b, x, y| v.pointer(k, b, x, y));
        let v = view.clone();
        p.on_scroll(move |x, y, dx, dy| v.scroll(x, y, dx, dy));
        let v = view.clone();
        p.on_key(move |t, pressed| v.key(&t, pressed));
        let v = view.clone();
        p.on_text(move |t| v.text(&t));
        let v = view.clone();
        let c = cursor.clone();
        p.on_resized(move |w, h| {
            v.resize(w, h);
            c.resized(w, h);
        });
        p.on_cursor_key(move |t, pressed, repeat| cursor.key(&t, pressed, repeat));
    }};
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn address_bar() {
        assert_eq!(normalize("example.com"), "https://example.com");
        assert_eq!(normalize("http://a.b/c"), "http://a.b/c");
        assert_eq!(normalize("weather berlin"), "https://duckduckgo.com/?q=weather+berlin");
        assert_eq!(normalize("c++ & rust"), "https://duckduckgo.com/?q=c%2B%2B+%26+rust");
        assert_eq!(normalize("localhost:8080"), "https://localhost:8080");
        assert_eq!(normalize(""), "about:blank");
    }
}
