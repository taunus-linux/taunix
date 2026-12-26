//! The window: shows the latest frame, turns mouse and keyboard events into control commands.
use super::canvas::{self, Image};
use super::keys::evdev;
use super::link::Event;
use crate::control::client::Sender;
use crate::control::command::Command;
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

const BTN_LEFT: u32 = 272;
const BTN_RIGHT: u32 = 273;
const BTN_MIDDLE: u32 = 274;
/// winit reports touchpad scrolling in pixels; this many make one wheel step.
const PIXELS_PER_STEP: f64 = 40.0;

struct Surface {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
}

pub struct App {
    tx: Sender,
    ui: Option<Surface>,
    image: Option<Image>,
    cursor: (f64, f64),
    keys: BTreeSet<u32>,
    buttons: BTreeSet<u32>,
    frames: u32,
    since: Instant,
}

impl App {
    pub fn new(tx: Sender) -> App {
        App {
            tx,
            ui: None,
            image: None,
            cursor: (0.0, 0.0),
            keys: BTreeSet::new(),
            buttons: BTreeSet::new(),
            frames: 0,
            since: Instant::now(),
        }
    }

    fn send(&self, c: Command) {
        let _ = self.tx.send(&c);
    }

    /// Window pixel -> fraction of the device screen, if the pointer is over the image.
    fn over_image(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let (img, ui) = (self.image.as_ref()?, self.ui.as_ref()?);
        let size = ui.window.inner_size();
        canvas::fit(size.width as f64, size.height as f64, img.width as f64, img.height as f64)
            .to_fraction(x, y)
    }

    /// Lift everything the device still thinks is held (focus left the window).
    fn release_all(&mut self) {
        for code in std::mem::take(&mut self.keys) {
            self.send(Command::Key(code, false));
        }
        for code in std::mem::take(&mut self.buttons) {
            self.send(Command::Button(code, false));
        }
    }

    fn count_frame(&mut self) {
        self.frames += 1;
        let secs = self.since.elapsed().as_secs_f64();
        if secs >= 1.0 {
            if let Some(ui) = &self.ui {
                ui.window
                    .set_title(&format!("Taunus remote - {:.1} fps", self.frames as f64 / secs));
            }
            (self.frames, self.since) = (0, Instant::now());
        }
    }

    fn redraw(&mut self) {
        let (Some(ui), Some(img)) = (self.ui.as_mut(), self.image.as_ref()) else { return };
        let size = ui.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if ui.surface.resize(w, h).is_err() {
            return;
        }
        if let Ok(mut buf) = ui.surface.buffer_mut() {
            canvas::draw(&mut buf, w.get() as usize, h.get() as usize, img);
            let _ = buf.present();
        }
    }
}

impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.ui.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Taunus remote")
            .with_inner_size(LogicalSize::new(1280.0, 800.0));
        let Ok(window) = el.create_window(attrs) else { return el.exit() };
        let window = Rc::new(window);
        let surface = softbuffer::Context::new(window.clone())
            .and_then(|c| softbuffer::Surface::new(&c, window.clone()));
        match surface {
            Ok(surface) => self.ui = Some(Surface { window, surface }),
            Err(e) => {
                eprintln!("tdt: window: {e}");
                el.exit();
            }
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, ev: Event) {
        match ev {
            Event::Frame(img) => {
                self.image = Some(img);
                self.count_frame();
                if let Some(ui) = &self.ui {
                    ui.window.request_redraw();
                }
            }
            Event::Closed(why) => {
                eprintln!("tdt: {why}");
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::Focused(false) => self.release_all(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                if let Some((x, y)) = self.over_image(position.x, position.y) {
                    self.send(Command::Move(x, y));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let code = match button {
                    MouseButton::Left => BTN_LEFT,
                    MouseButton::Right => BTN_RIGHT,
                    MouseButton::Middle => BTN_MIDDLE,
                    _ => return,
                };
                let down = state == ElementState::Pressed;
                // a release must always go out; a press only counts on the image
                if down && self.over_image(self.cursor.0, self.cursor.1).is_none() {
                    return;
                }
                if down {
                    self.buttons.insert(code);
                } else {
                    self.buttons.remove(&code);
                }
                self.send(Command::Button(code, down));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // winit: positive y = scroll up; the device counts down as positive
                let (h, v) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x as f64, y as f64),
                    MouseScrollDelta::PixelDelta(p) => {
                        (p.x / PIXELS_PER_STEP, p.y / PIXELS_PER_STEP)
                    }
                };
                self.send(Command::Axis(-v, -h));
            }
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                // the apps on the device repeat held keys themselves
                let Some(code) = evdev(event.physical_key) else { return };
                let down = event.state == ElementState::Pressed;
                if down {
                    self.keys.insert(code);
                } else {
                    self.keys.remove(&code);
                }
                self.send(Command::Key(code, down));
            }
            _ => {}
        }
    }
}
