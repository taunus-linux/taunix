//! Display: brightness, text size, font, info banner, wallpaper (and the experimental system bar
//! switches shown on the Developer page).
use crate::report::{report, save_setting, shell};
use crate::{worker, Backend, SettingsWindow, Theme};
use slint::ComponentHandle;
use taunus_core::hw::Backlight;
use taunus_core::settings::{write_text_files, Settings, FONTS, HUD_STEPS};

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
    show_stored(&b, &s);
    super::wallpaper::setup(ui);
    connect_switches(ui);
    connect_aod(ui, &s);
    connect_look(ui, backlight);
    connect_shell(ui);
}

/// The switches and sliders as they are stored.
fn show_stored(b: &Backend, s: &Settings) {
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
}

fn connect_switches(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    b.on_set_setting(move |key, v| {
        let key = key.to_string();
        if key == "wallpaper_mode" {
            super::wallpaper::set_mode(&weak, v);
            return;
        }
        worker::spawn(move || {
            save_setting(key, v != 0);
        });
    });
}

/// The always-on display.
fn connect_aod(ui: &SettingsWindow, s: &Settings) {
    let b = ui.global::<Backend>();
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
    // the shell reads these when the screen turns off (and every minute while it is off, for the
    // schedule)
    b.on_set_aod(|key, v| {
        let key = key.to_string();
        let value = match key.as_str() {
            "aod_clock" | "aod_light" | "aod_from" | "aod_until" => serde_json::Value::from(v),
            _ => serde_json::Value::from(v != 0),
        };
        worker::spawn(move || {
            save_setting(key, value);
        });
    });
}

/// Brightness, text size and font: this window previews, the rest follows.
fn connect_look(ui: &SettingsWindow, backlight: Backlight) {
    let b = ui.global::<Backend>();
    b.on_set_brightness(move |v| backlight.set(v));

    // dragging previews the size in this window only; letting go saves it and tells the shell
    let weak = ui.as_weak();
    b.on_preview_text_step(move |step| {
        if let Some(ui) = weak.upgrade() {
            taunus_theme::apply_text_scale!(
                ui.global::<Theme>(),
                taunus_core::settings::TEXT_STEPS[step as usize].1
            );
        }
    });
    b.on_set_text_step(move |step| {
        worker::spawn(move || {
            report("saving the text size", write_text_files(step as usize));
            shell(&format!("textsize {step}"));
        });
    });

    // this window follows at once; the shell rewrites the GTK file and follows too, apps when they
    // start
    let weak = ui.as_weak();
    b.on_set_font(move |i| {
        let Some(&font) = FONTS.get(i as usize) else { return };
        if let Some(ui) = weak.upgrade() {
            taunus_theme::apply_font!(ui.global::<Theme>(), font);
        }
        worker::spawn(move || {
            save_setting("font", font);
            shell("font");
        });
    });
}

/// What the shell draws: banner, system bar, animations, navigation.
fn connect_shell(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    b.on_set_hud_step(|step| {
        let secs = HUD_STEPS[step as usize];
        worker::spawn(move || {
            save_setting("hud_seconds", secs);
            shell("hud test");
        });
    });
    b.on_set_bar_right(|right| {
        let side = if right { "right" } else { "left" };
        worker::spawn(move || {
            save_setting("bar_side", side);
            shell(&format!("bar {side}"));
        });
    });
    b.on_set_sys_bar(|on| {
        worker::spawn(move || {
            save_setting("system_bar", on);
            shell(if on { "bar on" } else { "bar off" });
        });
    });
    let weak = ui.as_weak();
    b.on_set_animations(move |on| {
        if let Some(ui) = weak.upgrade() {
            taunus_theme::apply_animations!(ui.global::<Theme>(), on);
        }
        worker::spawn(move || {
            save_setting("animations", on);
            shell(if on { "animations on" } else { "animations off" });
        });
    });
    b.on_set_nav_home_button(|home| {
        worker::spawn(move || {
            save_setting("nav_home_button", home);
            shell(if home { "nav home" } else { "nav bar" });
        });
    });
    b.on_screen_off(|| {
        worker::spawn(|| {
            shell("screenoff");
        })
    });
}
