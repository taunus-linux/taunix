//! `TAUNUS_SHOT=<file.png>[:<w>x<h>]`: draw the program's window once with the software renderer
//! and write it as a PNG instead of showing it. Rust apps (taunus-app, feature `shot`) and the
//! other languages (libtaunus_ui) go through this same code, so their pictures can be compared
//! pixel by pixel. No wallpaper colours: the theme's defaults, so a picture does not depend on the
//! machine.
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use std::path::PathBuf;
use std::rc::Rc;

pub struct Shot {
    win: Rc<MinimalSoftwareWindow>,
    file: PathBuf,
    size: (u32, u32),
}

struct Platform(Rc<MinimalSoftwareWindow>);

impl slint::platform::Platform for Platform {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

/// Largest width or height of a picture.
const MAX_SIDE: u32 = 8192;

/// `<file>` or `<file>:<w>x<h>` (default 1280x800).
fn parse(v: &str) -> (PathBuf, (u32, u32)) {
    if let Some((f, s)) = v.rsplit_once(':') {
        if let Some((w, h)) =
            s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        {
            return (f.into(), (w, h));
        }
    }
    (v.into(), (1280, 800))
}

/// The software platform drawing into a window of `size`; fails if the size is out of range or the
/// program already has a platform.
fn install(size: (u32, u32)) -> Result<Rc<MinimalSoftwareWindow>, String> {
    let range = 1..=MAX_SIDE;
    if !range.contains(&size.0) || !range.contains(&size.1) {
        return Err(format!("size {}x{} is not within 1..={MAX_SIDE}", size.0, size.1));
    }
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Platform(win.clone())))
        .map_err(|e| format!("cannot set the software platform: {e:?}"))?;
    win.set_size(slint::PhysicalSize::new(size.0, size.1));
    Ok(win)
}

/// With TAUNUS_SHOT set: the software platform, installed before the first window is created. None
/// without it, or (with a message on stderr) when it cannot be used.
pub fn begin() -> Option<Shot> {
    let (file, size) = parse(&std::env::var("TAUNUS_SHOT").ok().filter(|v| !v.is_empty())?);
    match install(size) {
        Ok(win) => Some(Shot { win, file, size }),
        Err(e) => {
            eprintln!("TAUNUS_SHOT: {e}");
            None
        }
    }
}

impl Shot {
    /// After the window is shown and set up: let animations settle, draw, write the PNG.
    pub fn take(&self) -> Result<(), String> {
        for _ in 0..8 {
            slint::platform::update_timers_and_animations();
        }
        let (w, h) = self.size;
        self.win.request_redraw();
        let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
        self.win.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        let rgb: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let img = taunus_wallpaper::Image { w: w as usize, h: h as usize, rgb };
        taunus_wallpaper::write_png(&img, &self.file)
            .map_err(|e| format!("{}: {e}", self.file.display()))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn refuses_bad_size_and_second_platform() {
        for size in [(0, 800), (1280, 0), (100_000, 100_000)] {
            assert!(super::install(size).is_err(), "{size:?}");
        }
        assert!(super::install((4, 4)).is_ok());
        assert!(super::install((4, 4)).is_err());
    }

    #[test]
    fn size_suffix() {
        assert_eq!(super::parse("/a/b.png"), ("/a/b.png".into(), (1280, 800)));
        assert_eq!(super::parse("/a/b.png:640x480"), ("/a/b.png".into(), (640, 480)));
        assert_eq!(super::parse("c:/x.png"), ("c:/x.png".into(), (1280, 800)));
    }
}
