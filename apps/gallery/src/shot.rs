//! Screenshots of every page without a window.
use crate::{apply, render, CameraState, Focus, Gallery, Theme};
use slint::ComponentHandle;
use taunus_core::settings::TEXT_STEPS;
use taunus_wallpaper as wp;

/// --shot DIR: draw every page with the software renderer into DIR/<page>.png (no window). With
/// `tv`: the TV look on its 1280×720 canvas, every element drawn focused.
pub fn shots(
    dir: &std::path::Path,
    seed: u64,
    step: usize,
    tv: bool,
) -> Result<(), Box<dyn std::error::Error>> {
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
    let (w, h) = (1280u32, if tv { 720u32 } else { 800 });
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(win.clone()))).map_err(|e| format!("{e:?}"))?;
    win.set_size(slint::PhysicalSize::new(w, h));
    let ui = Gallery::new()?;
    taunus_theme::follow_language();
    ui.global::<Theme>().set_text_scale(TEXT_STEPS[step.min(4)].1);
    ui.set_text_step(step.min(4) as i32);
    apply(&ui, seed, render(seed));
    if tv {
        ui.set_form(1);
        ui.global::<Focus>().set_preview_all(true);
    }
    ui.show()?;
    std::fs::create_dir_all(dir)?;
    ui.set_camera_state(CameraState::Missing);
    for (i, name) in
        ["home", "settings", "lock", "controls", "overlays", "camera", "map"].iter().enumerate()
    {
        ui.set_page(i as i32);
        let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
        // drawn each time: what a page shows only starts to animate once it was there
        for _ in 0..12 {
            slint::platform::update_timers_and_animations();
            win.request_redraw();
            win.draw_if_needed(|r| {
                r.render(&mut buf, w as usize);
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let rgb: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        wp::write_png(
            &wp::Image { w: w as usize, h: h as usize, rgb },
            &dir.join(format!("{name}.png")),
        )?;
    }
    Ok(())
}
