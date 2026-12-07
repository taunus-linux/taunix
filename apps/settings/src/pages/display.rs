//! Display: brightness, text size, font, info banner, wallpaper (and the experimental system bar switches
//! shown on the Developer page).
use crate::{worker, Backend, SettingsWindow, Theme};
use slint::ComponentHandle;
use taunus_core::settings::{write_text_files, Settings, FONTS, HUD_STEPS};
use taunus_core::{control::send, hw::Backlight};

/// Values that other programs (the volume buttons, the shell) can change.
pub fn refresh(ui: &SettingsWindow) {
    ui.global::<Backend>().set_brightness(Backlight::new().get());
}

pub fn connect(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let backlight = Backlight::new();
    let s = Settings::load();
    refresh(ui);
    b.set_has_backlight(backlight.present());
    b.set_text_step(s.text_step() as i32);
    b.set_font(FONTS.iter().position(|&f| f == s.font()).unwrap_or(0) as i32);
    b.set_hud_step(HUD_STEPS.iter().position(|&v| v == s.hud_seconds()).unwrap_or(2) as i32);
    b.set_bar_right(s.bar_side() == "right");
    b.set_sys_bar(s.system_bar());
    b.set_animations(s.animations());
    b.set_nav_home_button(s.nav_home_button());
    b.set_adaptive_brightness(s.bool("adaptive_brightness"));
    b.set_high_contrast(s.bool("high_contrast"));
    b.set_wallpaper_mode(s.int("wallpaper_mode").unwrap_or(1).clamp(0, 2) as i32);
    b.set_picture_count(taunus_wallpaper::pictures().len() as i32);
    let weak = ui.as_weak();
    b.on_set_setting(move |key, v| {
        let key = key.to_string();
        let wallpaper = key == "wallpaper_mode";
        let value = if wallpaper { serde_json::Value::from(v) } else { serde_json::Value::from(v != 0) };
        if wallpaper {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Backend>().set_picture_count(taunus_wallpaper::pictures().len() as i32);
            }
        }
        let weak = weak.clone();
        worker::spawn(move || {
            let _ = Settings::save([(key, value)]);
            if wallpaper {
                send("wallpaper reload");
                follow_colours(&weak, taunus_wallpaper::current_seed());
            }
        });
    });
    let aod = s.aod();
    b.set_aod_on(aod.on);
    b.set_aod_clock(aod.clock as i32);
    b.set_aod_date(aod.date);
    b.set_aod_wallpaper(aod.wallpaper);
    b.set_aod_light(aod.light as i32);
    b.set_aod_sched(aod.scheduled);
    b.set_lock_screen_off(s.lock_on_screen_off());
    b.set_aod_from(aod.from as i32);
    b.set_aod_until(aod.until as i32);
    let weak = ui.as_weak();
    let tick = move || {
        if let Some(ui) = weak.upgrade() {
            let b = ui.global::<Backend>();
            b.set_aod_now(taunus_core::time::strftime("%H:%M").into());
            b.set_aod_today(taunus_core::time::strftime("%A, %-d %B").into());
        }
    };
    tick();
    b.on_aod_tick(tick);
    // the shell reads these when the screen turns off (and every minute while it is off, for the schedule)
    b.on_set_aod(|key, v| {
        let key = key.to_string();
        let value = match key.as_str() {
            "aod_clock" | "aod_light" | "aod_from" | "aod_until" => serde_json::Value::from(v),
            _ => serde_json::Value::from(v != 0),
        };
        worker::spawn(move || {
            let _ = Settings::save([(key, value)]);
        });
    });

    b.on_set_brightness(move |v| backlight.set(v));

    // dragging previews the size in this window only; letting go saves it and tells the shell
    let weak = ui.as_weak();
    b.on_preview_text_step(move |step| {
        if let Some(ui) = weak.upgrade() {
            taunus_theme::apply_text_scale!(ui.global::<Theme>(), taunus_core::settings::TEXT_STEPS[step as usize].1);
        }
    });
    b.on_set_text_step(move |step| {
        worker::spawn(move || {
            let _ = write_text_files(step as usize);
            send(&format!("textsize {step}"));
        });
    });

    // this window follows at once; the shell rewrites the GTK file and follows too, apps when they start
    let weak = ui.as_weak();
    b.on_set_font(move |i| {
        let Some(&font) = FONTS.get(i as usize) else { return };
        if let Some(ui) = weak.upgrade() {
            taunus_theme::apply_font!(ui.global::<Theme>(), font);
        }
        worker::spawn(move || {
            let _ = Settings::save([("font".to_string(), font.into())]);
            send("font");
        });
    });

    b.on_set_hud_step(|step| {
        let secs = HUD_STEPS[step as usize];
        worker::spawn(move || {
            let _ = Settings::save([("hud_seconds".to_string(), secs.into())]);
            send("hud test");
        });
    });
    b.on_set_bar_right(|right| {
        let side = if right { "right" } else { "left" };
        worker::spawn(move || {
            let _ = Settings::save([("bar_side".to_string(), side.into())]);
            send(&format!("bar {side}"));
        });
    });
    b.on_set_sys_bar(|on| {
        worker::spawn(move || {
            let _ = Settings::save([("system_bar".to_string(), on.into())]);
            send(if on { "bar on" } else { "bar off" });
        });
    });
    let weak = ui.as_weak();
    b.on_set_animations(move |on| {
        if let Some(ui) = weak.upgrade() {
            taunus_theme::apply_animations!(ui.global::<Theme>(), on);
        }
        worker::spawn(move || {
            let _ = Settings::save([("animations".to_string(), on.into())]);
            send(if on { "animations on" } else { "animations off" });
        });
    });
    b.on_set_nav_home_button(|home| {
        worker::spawn(move || {
            let _ = Settings::save([("nav_home_button".to_string(), home.into())]);
            send(if home { "nav home" } else { "nav bar" });
        });
    });
    b.on_screen_off(|| {
        worker::spawn(|| {
            send("screenoff");
        })
    });

    let weak = ui.as_weak();
    b.on_new_wallpaper(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.global::<Backend>().set_wallpaper_busy(true);
        let weak = ui.as_weak();
        worker::spawn(move || {
            // the shell renders and applies it (and records the new seed); this window follows once that is done
            // colours follow as soon as the seed is chosen; the spinner stays until the image is rendered
            let before = taunus_wallpaper::current_seed();
            send("wallpaper new");
            let mut seed = before;
            for _ in 0..50 {
                seed = taunus_wallpaper::current_seed();
                if seed != before {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            follow_colours(&weak, seed);
            if seed != before {
                wait_rendered(seed);
            }
            let _ = weak.upgrade_in_event_loop(|ui| ui.global::<Backend>().set_wallpaper_busy(false));
        });
    });
}

fn wait_rendered(seed: u64) {
    for _ in 0..150 {
        if taunus_wallpaper::rendered(seed) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// This window takes the colours of wallpaper `seed` (worker thread). A picture's are read from the shell's render,
/// so that the photo is not decoded here as well.
fn follow_colours(ui: &slint::Weak<SettingsWindow>, seed: u64) {
    if seed & taunus_wallpaper::PICTURE != 0 {
        wait_rendered(seed);
    }
    let scheme = taunus_wallpaper::scheme_of(seed);
    let _ = ui.upgrade_in_event_loop(move |ui| crate::fade_colours(&ui, scheme));
}
