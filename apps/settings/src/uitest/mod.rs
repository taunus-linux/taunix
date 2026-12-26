//! Drives the real windows with the software renderer and synthetic input (no display needed):
//! `cargo test -p taunus-settings --features shot`. With TAUNUS_UITEST_SHOTS set, PNGs go there.
use super::*;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

mod keys;
mod pictures;
mod questions;
mod touch;

struct P(Rc<MinimalSoftwareWindow>);
impl slint::platform::Platform for P {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

pub struct Rig {
    pub win: Rc<MinimalSoftwareWindow>,
    pub ui: SettingsWindow,
    /// Back presses that nothing in the window took
    pub backs: Rc<Cell<u32>>,
    size: (u32, u32),
}

thread_local! {
    /// the platform can be set once per thread: every window of a test thread is this one
    static WIN: Rc<MinimalSoftwareWindow> = {
        let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let platform = Box::new(P(win.clone()));
        slint::platform::set_platform(platform).map_err(|e| format!("{e:?}")).unwrap();
        win
    };
}

/// A tablet: touch first.
pub fn rig() -> Rig {
    rig_as(false)
}

/// `tv`: the TV look on its 1280×720 canvas, keys first; else the tablet.
pub fn rig_as(tv: bool) -> Rig {
    let win = WIN.with(|w| w.clone());
    let size = (1280, if tv { 720 } else { 800 });
    win.set_size(slint::PhysicalSize::new(size.0, size.1));
    let ui = SettingsWindow::new().unwrap();
    taunus_theme::follow_language();
    let backs = Rc::new(Cell::new(0));
    let b = backs.clone();
    taunus_theme::attach!(ui, back = move || b.set(b.get() + 1));
    // whatever the PC running this is set to
    ui.global::<Theme>().set_device_form_factor(if tv { FormFactor::Tv } else { FormFactor::Tab });
    if tv {
        taunus_focus::note_key();
    }
    ui.show().unwrap();
    win.dispatch_event(WindowEvent::WindowActiveChanged(true));
    Rig { win, ui, backs, size }
}

pub fn shots() -> Option<String> {
    std::env::var("TAUNUS_UITEST_SHOTS").ok()
}

impl Rig {
    fn draw(&self) -> Vec<slint::Rgb8Pixel> {
        let (w, h) = self.size;
        let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
        self.win.request_redraw();
        self.win.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        buf
    }
    pub fn settle(&self) {
        for _ in 0..6 {
            slint::platform::update_timers_and_animations();
            self.draw();
        }
    }
    /// Timers and animations run for `ms`.
    pub fn wait(&self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
            self.draw();
        }
    }
    pub fn type_text(&self, s: &str) {
        for c in s.chars() {
            taunus_focus::send_key(self.ui.window(), &c.to_string());
        }
        self.settle();
    }
    pub fn key(&self, k: Key) {
        let t: slint::SharedString = k.into();
        taunus_focus::send_key(self.ui.window(), &t);
        self.settle();
    }
    /// A key, then everything that follows it (page previews, slides).
    pub fn press(&self, k: Key) {
        self.key(k);
        self.wait(480);
    }
    /// The accessible label of the focused element.
    pub fn focus(&self) -> String {
        taunus_focus::focused_label(self.ui.window()).unwrap_or_default()
    }
    /// Press Down until `label` has the focus.
    pub fn down_to(&self, label: &str) {
        for _ in 0..30 {
            if self.focus() == label {
                return;
            }
            self.press(Key::DownArrow);
        }
        panic!("never reached {label:?}; focus is on {:?}", self.focus());
    }
    pub fn tap(&self, x: f32, y: f32) {
        let position = slint::LogicalPosition::new(x, y);
        self.win.dispatch_event(WindowEvent::PointerMoved { position });
        self.win.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        self.win.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        self.settle();
    }
    /// The window as a PNG (for looking at).
    pub fn png(&self, path: &str) {
        self.wait(300); // popups fade in
        let rgb: Vec<u8> = self.draw().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        taunus_wallpaper::write_png(
            &taunus_wallpaper::Image { w, h, rgb },
            std::path::Path::new(path),
        )
        .unwrap();
    }
    /// `<form>-<name>.png` into the shots folder, if there is one.
    pub fn shot(&self, name: &str) {
        if let Some(d) = shots() {
            let form = if self.size.1 == 720 { "tv" } else { "tab" };
            self.png(&format!("{d}/{form}-{name}.png"));
        }
    }
}
