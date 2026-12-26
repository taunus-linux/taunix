//! taunus-gallery [--seed N] [--shot DIR [--form-factor tv]]: every widget, arranged like the real
//! screens, with the colours of a freshly rendered wallpaper. The toolbar switches pages, renders a
//! new wallpaper and cycles the text size. Does not touch settings.json. On the device it is an app
//! of debug builds only (xtask).
taunus_i18n::load!();
use slint::ComponentHandle;
use taunus_core::settings::TEXT_STEPS;
use taunus_theme::Look;
use taunus_wallpaper as wp;

slint::include_modules!();

mod args;
#[cfg(test)]
mod focus_tests;
mod pages;
mod shot;

fn random_seed() -> u64 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    (t ^ (t >> 17) ^ std::process::id() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) % 1_000_000
}

type Loaded = std::io::Result<(Look, u128)>;

fn render(seed: u64) -> Loaded {
    let t = std::time::Instant::now();
    let look = Look::for_seed(seed, (1280, 800))?;
    Ok((look, t.elapsed().as_millis()))
}

fn apply(ui: &Gallery, seed: u64, res: Loaded) {
    ui.set_busy(false);
    match res {
        Ok((look, ms)) => {
            // the toolbar's text size, not settings.json
            let scale = ui.global::<Theme>().get_text_scale();
            taunus_theme::apply!(ui.global::<Theme>(), &look);
            ui.global::<Theme>().set_text_scale(scale);
            ui.set_info(
                taunus_i18n::t!("gallery.info", seed, ms, wp::hex(look.scheme.accent)).into(),
            );
        }
        Err(e) => ui.set_info(taunus_i18n::t!("gallery.wallpaper-error", e).into()),
    }
}

/// Render (or reuse) a wallpaper off the UI thread, then apply image + colours.
fn load(ui: &Gallery, seed: u64) {
    ui.set_busy(true);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let res = render(seed);
        let _ = weak.upgrade_in_event_loop(move |ui| apply(&ui, seed, res));
    });
}

fn main() -> Result<(), slint::PlatformError> {
    let args = args::Args::parse(std::env::args().skip(1)).unwrap_or_else(|e| {
        eprintln!("taunus-gallery: {e}");
        std::process::exit(2);
    });
    let seed = args.seed.unwrap_or_else(random_seed);
    if let Some(dir) = &args.shot {
        if let Err(e) = shot::shots(dir, seed, args.text_step, args.tv) {
            eprintln!("taunus-gallery: {e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    let no_display =
        std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_none();
    let use_fb = args.fb || (no_display && taunus_fb::available());
    if use_fb {
        taunus_fb::init()?;
    }
    let ui = Gallery::new()?;
    taunus_theme::follow_language();
    if !use_fb {
        slint::set_xdg_app_id("org.taunus.Gallery")?;
    }
    taunus_theme::attach!(ui);
    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-gallery");
    let set_step = {
        let weak = ui.as_weak();
        move |s: i32| {
            if let Some(ui) = weak.upgrade() {
                let s = (s.max(0) as usize).min(TEXT_STEPS.len() - 1);
                ui.global::<Theme>().set_text_scale(TEXT_STEPS[s].1);
            }
        }
    };
    set_step(ui.get_text_step());
    ui.on_text_step_changed(set_step);
    {
        let weak = ui.as_weak();
        ui.on_new_wallpaper(move || {
            if let Some(ui) = weak.upgrade() {
                load(&ui, random_seed());
            }
        });
    }
    pages::wire_map(&ui);
    pages::wire_camera(&ui);
    load(&ui, seed);
    let weak = ui.as_weak();
    let _fps = taunus_perf::attach(ui.window(), "gallery", move |t| {
        if let Some(ui) = weak.upgrade() {
            ui.set_fps(t);
        }
    });
    eprintln!("taunus-gallery: fps log {}", taunus_perf::log_path("gallery").display());
    ui.run()
}
