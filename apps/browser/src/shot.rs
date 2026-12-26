//! `--shot PAGE.png OUT.png [loading]`: the window drawn offscreen with PAGE.png as the page.
use crate::{BrowserWindow, WebPage};
use slint::ComponentHandle;

/// Runs `--shot` with the arguments after it.
pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let (page, out, loading) = parse(args)?;
    draw(page, out, loading)
}

fn parse(args: &[String]) -> Result<(&str, &str, bool), &'static str> {
    match args {
        [page, out, rest @ ..] => Ok((page, out, !rest.is_empty())),
        _ => Err("usage: taunus-browser --shot PAGE.png OUT.png [loading]"),
    }
}

fn draw(page: &str, out: &str, loading: bool) -> Result<(), Box<dyn std::error::Error>> {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use std::rc::Rc;
    struct P(Rc<MinimalSoftwareWindow>);
    impl slint::platform::Platform for P {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }
    let (w, h) = (1280u32, 800u32);
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(win.clone()))).map_err(|e| format!("{e:?}"))?;
    win.set_size(slint::PhysicalSize::new(w, h));
    let ui = BrowserWindow::new()?;
    taunus_theme::follow_language();
    let p = ui.global::<WebPage>();
    p.set_frame(
        slint::Image::load_from_path(std::path::Path::new(page)).map_err(|_| "page image")?,
    );
    p.set_url("https://example.com/".into());
    p.set_title("Example Domain".into());
    p.set_can_back(true);
    p.set_loading(loading);
    p.set_progress(0.6);
    ui.show()?;
    win.request_redraw();
    let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
    win.draw_if_needed(|r| {
        r.render(&mut buf, w as usize);
    });
    let rgb: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    taunus_wallpaper::write_png(
        &taunus_wallpaper::Image { w: w as usize, h: h as usize, rgb },
        std::path::Path::new(out),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn missing_arguments_are_refused() {
        let args = ["in.png", "out.png"].map(String::from);
        assert_eq!(parse(&args), Ok(("in.png", "out.png", false)));
        assert!(parse(&args[..1]).is_err());
    }
}
