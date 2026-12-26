//! Taunus Browser: one page, an address bar and back/forward/reload. `taunus-browser [URL]`.
taunus_i18n::load!();
use slint::ComponentHandle;
use taunus_browser::{Event, WebView};
use taunus_theme::Look;

slint::include_modules!();

const APP_ID: &str = "org.taunus.Browser";
const HOME: &str = "https://duckduckgo.com/";

#[cfg(feature = "shot")]
fn shot(page: &str, out: &str, loading: bool) -> Result<(), Box<dyn std::error::Error>> {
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // before any thread: SIGTERM waits for the handler below (saves the page)
    taunus_core::lifecycle::block_terminate();
    #[cfg(feature = "shot")]
    {
        let a: Vec<String> = std::env::args().collect();
        if a.get(1).map(|s| s.as_str()) == Some("--shot") {
            return shot(&a[2], &a[3], a.get(4).is_some());
        }
    }
    let ui = BrowserWindow::new()?;
    taunus_theme::follow_language();
    slint::set_xdg_app_id(APP_ID)?;
    taunus_theme::attach!(ui);
    // an address given to us, else where we were last, else the start page
    let url = std::env::args()
        .nth(1)
        .or_else(|| {
            taunus_core::lifecycle::load_state("browser")
                .and_then(|v| v["url"].as_str().map(str::to_string))
        })
        .unwrap_or_else(|| HOME.into());
    let web = WebView::new(&taunus_browser::normalize(&url))?;
    taunus_browser::bind!(ui, web);

    // remember the page (also for being ended in the background)
    web.on_event(|ev| {
        if let Event::Url(u) = ev {
            if u.starts_with("http") {
                taunus_core::lifecycle::save_state("browser", &serde_json::json!({ "url": u }));
            }
        }
    });
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| taunus_core::lifecycle::exit());
    });

    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let look = Look::current((1280, 800)).ok();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Some(look) = look {
                taunus_theme::apply!(ui.global::<Theme>(), &look);
            }
        });
    });
    // pages follow the system text size
    web.set_zoom(ui.global::<Theme>().get_text_scale() as f64);

    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-browser");
    ui.run()?;
    Ok(())
}
