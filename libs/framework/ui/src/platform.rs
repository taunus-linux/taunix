//! What `taunus_app::main!` does for a Rust window, for an interpreted one: language, app ID, form
//! factor, focus engine and keys, on-screen keyboard, the wallpaper's colours, devtools. Keep in
//! step with `taunus_theme::attach!`, `apply!`, `watch_keyboard!` and `taunus_app::main!`: these
//! are the same steps through the interpreter's API.
use slint::{ComponentHandle, Timer, TimerMode};
use slint_interpreter::{ComponentInstance, Value};
use std::time::Duration;
use taunus_core::form::{form_factor, FormFactor};
use taunus_focus::Dir;
use taunus_theme::Look;

fn set(ui: &ComponentInstance, global: &str, prop: &str, v: Value) {
    if let Err(e) = ui.set_global_property(global, prop, v) {
        eprintln!("taunus-ui: {global}.{prop}: {e}");
    }
}

/// A handler of one of the `Focus` global's callbacks.
type FocusHandler = Box<dyn Fn(&[Value]) -> Value>;

fn color(c: slint::Color) -> Value {
    Value::Brush(slint::Brush::SolidColor(c))
}

fn dir(v: Option<&Value>) -> Dir {
    match v {
        Some(Value::EnumerationValue(_, d)) if d == "up" => Dir::Up,
        Some(Value::EnumerationValue(_, d)) if d == "down" => Dir::Down,
        Some(Value::EnumerationValue(_, d)) if d == "left" => Dir::Left,
        _ => Dir::Right,
    }
}

/// `taunus_theme::attach!(ui)`: form factor, focus engine, Back (the shell's), the on-screen
/// keyboard.
pub fn attach(ui: &ComponentInstance) {
    let tv = form_factor() == FormFactor::Tv;
    set(
        ui,
        "Theme",
        "device-form-factor",
        Value::EnumerationValue("FormFactor".into(), if tv { "tv" } else { "tab" }.into()),
    );
    let w = ui.as_weak();
    let on = |name: &str, f: FocusHandler| {
        if let Err(e) = ui.set_global_callback("Focus", name, f) {
            eprintln!("taunus-ui: Focus.{name}: {e}");
        }
    };
    let ws = w.clone();
    on(
        "step",
        Box::new(move |a| {
            Value::Bool(
                ws.upgrade().is_some_and(|ui| taunus_focus::step(ui.window(), dir(a.first()))),
            )
        }),
    );
    let ws = w.clone();
    on(
        "settle",
        Box::new(move |_| {
            if let Some(ui) = ws.upgrade() {
                taunus_focus::settle_soon(ui.window());
            }
            Value::Void
        }),
    );
    let ws = w.clone();
    on(
        "enter",
        Box::new(move |a| {
            if let Some(ui) = ws.upgrade() {
                taunus_focus::enter(ui.window(), dir(a.first()));
            }
            Value::Void
        }),
    );
    taunus_focus::install_hook();
    taunus_theme::__winit(ui.window());
    let wv = w.clone();
    taunus_focus::register(
        ui.window(),
        tv,
        move |v| {
            if let Some(ui) = wv.upgrade() {
                set(&ui, "Focus", "visible", Value::Bool(v));
            }
        },
        taunus_theme::shell_back,
    );
    let wh = w.clone();
    taunus_focus::set_hold(ui.window(), move |v| {
        if let Some(ui) = wh.upgrade() {
            set(&ui, "Focus", "hold", Value::Bool(v));
        }
    });
    watch_keyboard(ui);
}

/// `taunus_theme::watch_keyboard!(ui)`.
fn watch_keyboard(ui: &ComponentInstance) {
    let weak = ui.as_weak();
    let last = std::cell::Cell::new(None::<Option<taunus_core::keyboard::Rect>>);
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(60), move || {
        let now = taunus_core::keyboard::current();
        if last.replace(Some(now)) == Some(now) {
            return;
        }
        if let Some(ui) = weak.upgrade() {
            let r = now.unwrap_or_default();
            for (p, v) in
                [("keyboard-x", r.x), ("keyboard-y", r.y), ("keyboard-w", r.w), ("keyboard-h", r.h)]
            {
                set(&ui, "Theme", p, Value::Number(v as f64));
            }
        }
    });
    Box::leak(Box::new(timer));
}

/// `taunus_theme::apply!`: the wallpaper's colours, text size, animations, font, wallpaper images.
pub fn apply(ui: &ComponentInstance, look: &Look) {
    let s = &look.scheme;
    for (p, c) in [
        ("accent", s.accent),
        ("on-accent", s.on_accent),
        ("background", s.background),
        ("surface", s.surface),
        ("surface-high", s.surface_high),
    ] {
        set(ui, "Theme", p, color(Look::color(c)));
    }
    set(ui, "Theme", "text-scale", Value::Number(look.text_scale as f64));
    set(ui, "Theme", "animations", Value::Bool(look.animations));
    set(ui, "Theme", "font", Value::String(look.font.into()));
    if let Some((sharp, blur)) = look.images() {
        set(ui, "Theme", "wallpaper", Value::Image(sharp));
        set(ui, "Theme", "wallpaper-blur", Value::Image(blur));
    }
}

/// The wallpaper's colours, computed off the UI thread and applied when ready.
pub fn follow_look(ui: &ComponentInstance) {
    let size = ui.window().size();
    let size = if size.width > 0 && size.height > 0 {
        (size.width as usize, size.height as usize)
    } else {
        (1280, 800)
    };
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        if let Ok(look) = Look::current(size) {
            let _ = weak.upgrade_in_event_loop(move |ui| apply(&ui, &look));
        }
    });
}
