// Files (docs/FILES.md): the file manager, and with the name taunus-filechooser the chooser other
// programs open.
// No `//!`: src/bin/taunus-filechooser.rs includes this file.
use taunus_app::{App, ComponentHandle as _, Context};

taunus_app::main!(FilesApp, FilesWindow);

mod actions;
mod browse;
mod control;
mod jobs;
mod media;
mod picture;
mod show;
mod text;
#[cfg(all(test, feature = "shot"))]
mod uitest;
mod view;

use browse::Browser;
use std::path::PathBuf;
use taunus_fs::chooser::{Request, PROGRAM};

pub const CHOOSER_APP_ID: &str = "org.taunus.FileChooser";

struct FilesApp {
    control: control::Shared,
    /// keeps the shell from ending the chooser, and the app waiting for it
    _busy: Option<taunus_core::lifecycle::Busy>,
}

impl App for FilesApp {
    type Window = FilesWindow;

    fn create(ui: &FilesWindow, _cx: &Context) -> FilesApp {
        let request = (env!("CARGO_BIN_NAME") == PROGRAM).then(|| {
            let arg = std::env::args().nth(1).unwrap_or_default();
            Request::parse(&arg).unwrap_or_else(|e| fail(&e))
        });
        let busy = request.is_some().then(|| {
            if let Err(e) = taunus_app::set_xdg_app_id(CHOOSER_APP_ID) {
                eprintln!("{}: app id: {e}", env!("CARGO_BIN_NAME"));
            }
            taunus_core::lifecycle::busy()
        });
        // `taunus-files <folder>`: shown by the Files that runs already, if one does
        let folder =
            request.is_none().then(|| std::env::args_os().nth(1).map(PathBuf::from)).flatten();
        if folder.as_deref().is_some_and(taunus_fs::open::hand) {
            std::process::exit(0);
        }
        let browser = Browser::new(
            taunus_fs::Root::home().unwrap_or_else(|e| fail(&text::error(&e))),
            request,
        );
        let control = control::wire(ui, browser);
        if control.borrow().browser.request.is_none() {
            let weak = ui.as_weak();
            taunus_fs::open::listen(move |folder| {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.global::<Files>().invoke_goto(folder.to_string_lossy().as_ref().into())
                });
            });
        }
        if let Some(folder) = folder {
            ui.global::<Files>().invoke_goto(folder.to_string_lossy().as_ref().into());
        }
        FilesApp { control, _busy: busy }
    }

    fn save_state(&self, _ui: &FilesWindow) -> Option<taunus_app::serde_json::Value> {
        let c = self.control.borrow();
        c.browser.request.is_none().then(|| taunus_app::json!({ "folder": c.browser.dir.to_str() }))
    }

    fn restore_state(&mut self, ui: &FilesWindow, state: taunus_app::serde_json::Value) {
        let mut c = self.control.borrow_mut();
        // the chooser always starts where it is asked to
        if let (None, Some(folder)) = (&c.browser.request, state["folder"].as_str()) {
            // gone meanwhile: stay at home
            if let Err(e) = c.browser.go(std::path::Path::new(folder)) {
                eprintln!("taunus-files: {folder}: {e:?}");
            }
            view::render(ui, &c.browser);
        }
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{}: {message}", env!("CARGO_BIN_NAME"));
    std::process::exit(1);
}
