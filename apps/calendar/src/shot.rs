//! `--shot EVENTS.json OUT.png`: the window with sample events, drawn headlessly (PC previews).
use crate::service::message;
use crate::CalendarWindow;
use slint::ComponentHandle;

/// The two paths after `--shot`.
pub fn paths(args: &[String]) -> Result<(&str, &str), &'static str> {
    match args {
        [events, out, ..] => Ok((events, out)),
        _ => Err("usage: taunus-calendar --shot EVENTS.json OUT.png"),
    }
}

pub fn run(events: &str, out: &str) -> Result<(), Box<dyn std::error::Error>> {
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
    let ui = CalendarWindow::new()?;
    taunus_theme::follow_language();
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(events)?)?;
    message(&ui, serde_json::json!({"accounts": v["accounts"], "syncing": false}));
    message(&ui, serde_json::json!({"events": v["events"]}));
    ui.show()?;
    for _ in 0..6 {
        slint::platform::update_timers_and_animations();
    }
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
    #[test]
    fn missing_paths_are_a_usage_error() {
        assert!(super::paths(&[]).is_err());
        assert!(super::paths(&["events.json".into()]).is_err());
    }
}
