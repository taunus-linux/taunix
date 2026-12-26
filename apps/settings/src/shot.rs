//! `--shot-setup DIR`: PNGs of the Setup steps, drawn with the software renderer (no display).
use crate::{Backend, NetRow, SettingsWindow};
use slint::ComponentHandle;

pub fn setup(dir: &str) -> Result<(), Box<dyn std::error::Error>> {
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
    let ui = SettingsWindow::new()?;
    taunus_theme::follow_language();
    let b = ui.global::<Backend>();
    b.set_setup(true);
    b.set_setup_count(3);
    b.set_setup_pos(-1);
    b.set_setup_page(-1);
    b.set_wifi_on(true);
    b.set_wifi_status("Not connected".into());
    b.set_setup_title("Welcome to Taunus".into());
    b.set_setup_sub("Let’s get your device ready: Wi-Fi, the screen and a passcode. It only takes a minute. All of it can be changed later in Settings.".into());
    b.set_setup_next_label("Set Up".into());
    b.set_text_step(1);
    b.set_brightness(0.6);
    ui.show()?;
    let snap = |name: &str, ui: &SettingsWindow| -> Result<(), Box<dyn std::error::Error>> {
        for _ in 0..8 {
            slint::platform::update_timers_and_animations();
        }
        win.request_redraw();
        let mut buf = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
        win.draw_if_needed(|r| {
            r.render(&mut buf, w as usize);
        });
        let rgb: Vec<u8> = buf.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        let _ = ui;
        std::fs::create_dir_all(dir)?;
        taunus_wallpaper::write_png(
            &taunus_wallpaper::Image { w: w as usize, h: h as usize, rgb },
            &std::path::Path::new(dir).join(format!("{name}.png")),
        )?;
        Ok(())
    };
    snap("1-welcome", &ui)?;
    b.set_setup_a11y(true);
    snap("1b-accessibility", &ui)?;
    b.set_setup_a11y(false);
    b.set_setup_pos(0);
    b.set_setup_page(0);
    b.set_wifi_rows(
        std::rc::Rc::new(slint::VecModel::from(vec![
            NetRow {
                id: "a".into(),
                title: "Home".into(),
                subtitle: "Secured".into(),
                level: 3,
                secured: true,
                kind: "".into(),
                paired: false,
                connected: false,
                busy: false,
                expanded: false,
                error: false,
            },
            NetRow {
                id: "b".into(),
                title: "Neighbour".into(),
                subtitle: "Wrong password".into(),
                level: 2,
                secured: true,
                kind: "".into(),
                paired: false,
                connected: false,
                busy: false,
                expanded: true,
                error: true,
            },
            NetRow {
                id: "c".into(),
                title: "Cafe".into(),
                subtitle: "Open".into(),
                level: 1,
                secured: false,
                kind: "".into(),
                paired: false,
                connected: false,
                busy: false,
                expanded: false,
                error: false,
            },
        ]))
        .into(),
    );
    snap("2-wifi", &ui)?;
    b.set_ask_password("Home".into());
    snap("2b-wifi-password", &ui)?;
    b.set_ask_password("".into());
    b.set_setup_pos(1);
    b.set_setup_page(2);
    snap("3-display", &ui)?;
    b.set_setup_pos(2);
    b.set_setup_page(5);
    snap("4-security", &ui)?;
    b.set_pc_enabled(true);
    snap("4c-passcode-set", &ui)?;
    b.set_setup_pos(3);
    b.set_setup_page(-1);
    b.set_setup_title("You’re all set".into());
    b.set_setup_sub("Swipe up from the bottom edge to go home. Settings are behind the gear on the home screen.".into());
    b.set_setup_next_label("Let’s go".into());
    snap("5-done", &ui)?;
    Ok(())
}
