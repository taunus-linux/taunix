use crate::{control, slint, Browser, Files, FilesWindow, Focus, FocusDir, FormFactor, Theme};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, WindowEvent};
use slint::ComponentHandle;
use std::rc::Rc;
use std::time::Duration;
use taunus_fs::chooser::Request;

struct P(Rc<MinimalSoftwareWindow>);
impl slint::platform::Platform for P {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

thread_local! {
    static WIN: Rc<MinimalSoftwareWindow> = {
        let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(P(win.clone())))
            .map_err(|e| format!("{e:?}"))
            .unwrap();
        win
    };
}

pub struct Rig {
    pub ui: FilesWindow,
    pub control: control::Shared,
    pub home: tempfile::TempDir,
    win: Rc<MinimalSoftwareWindow>,
    size: (u32, u32),
}

fn fill(home: &std::path::Path) {
    for d in ["Documents", "Music", "Pictures"] {
        std::fs::create_dir(home.join(d)).unwrap();
    }
    std::fs::write(home.join("notes.txt"), "hello").unwrap();
    std::fs::write(home.join("photo.jpg"), vec![0u8; 1_500_000]).unwrap();
    std::fs::write(home.join("Documents/notes.txt"), "older").unwrap();
}

pub fn rig(request: Option<Request>, tv: bool) -> Rig {
    let home = tempfile::tempdir().unwrap();
    fill(home.path());
    let win = WIN.with(|w| w.clone());
    let size = (1280, if tv { 720 } else { 800 });
    win.set_size(slint::PhysicalSize::new(size.0, size.1));
    let ui = FilesWindow::new().unwrap();
    taunus_app::__theme::follow_language();
    taunus_app::__theme::attach!(ui);
    ui.global::<Theme>().set_device_form_factor(if tv { FormFactor::Tv } else { FormFactor::Tab });
    if tv {
        taunus_focus::note_key();
    }
    let control =
        control::wire(&ui, Browser::new(taunus_fs::Root::new(home.path()).unwrap(), request));
    ui.show().unwrap();
    win.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let r = Rig { ui, control, home, win, size };
    r.settle();
    r
}

impl Rig {
    pub fn files(&self) -> Files<'_> {
        self.ui.global::<Files>()
    }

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
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(30));
            slint::platform::update_timers_and_animations();
            self.draw();
        }
    }

    pub fn key(&self, k: Key) {
        let t: slint::SharedString = k.into();
        taunus_focus::send_key(self.ui.window(), &t);
        self.settle();
    }

    pub fn focus(&self) -> String {
        taunus_focus::focused_label(self.ui.window()).unwrap_or_default()
    }

    /// There is no event loop to hear from the job: ask until it has ended.
    pub fn finish_job(&self) {
        for _ in 0..200 {
            self.files().invoke_job_done();
            if self.control.borrow().job.is_none() {
                return self.settle();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the job did not end");
    }

    pub fn row(&self, name: &str) -> i32 {
        self.control
            .borrow()
            .browser
            .entries
            .iter()
            .position(|e| e.name == name)
            .unwrap_or_else(|| panic!("no {name}")) as i32
    }

    pub fn shot(&self, name: &str) {
        let Ok(d) = std::env::var("TAUNUS_UITEST_SHOTS") else { return };
        self.settle();
        let rgb: Vec<u8> = self.draw().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        std::fs::create_dir_all(&d).unwrap();
        let image =
            taunus_wallpaper::Image { w: self.size.0 as usize, h: self.size.1 as usize, rgb };
        taunus_wallpaper::write_png(&image, &std::path::Path::new(&d).join(format!("{name}.png")))
            .unwrap();
    }
}
