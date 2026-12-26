//! `attach!`: what every window does once to take part in the platform (form factor, focus,
//! keyboard).

/// Hook a window up to the platform: `taunus_theme::attach!(ui)` (apps: Back with nothing left to
/// go back to asks the shell) or `taunus_theme::attach!(win, back = move || …)` (own fallback).
/// Sets the form factor, connects the focus engine (taunus-focus) and its `Focus` global, and
/// follows the on-screen keyboard (`watch_keyboard!`). `Theme`, `Focus`, `FocusDir` and
/// `FormFactor` must be in scope (export them from the app's main .slint file). Shell surfaces use
/// `attach!(win, back = …, osk = false)`: they never move for the on-screen keyboard, so they skip
/// following it.
#[macro_export]
macro_rules! attach {
    ($ui:expr) => {
        $crate::attach!($ui, back = || $crate::shell_back())
    };
    ($ui:expr, back = $back:expr) => {{
        $crate::attach!(@core $ui, $back);
        $crate::watch_keyboard!($ui);
    }};
    ($ui:expr, back = $back:expr, osk = false) => {
        $crate::attach!(@core $ui, $back)
    };
    (@core $ui:expr, $back:expr) => {{
        use $crate::__slint::ComponentHandle as _;
        let ui = &$ui;
        let tv = $crate::__core::form::form_factor() == $crate::__core::form::FormFactor::Tv;
        let factor = if tv { FormFactor::Tv } else { FormFactor::Tab };
        ui.global::<Theme>().set_device_form_factor(factor);
        let dir = |d: FocusDir| match d {
            FocusDir::Up => $crate::__focus::Dir::Up,
            FocusDir::Down => $crate::__focus::Dir::Down,
            FocusDir::Left => $crate::__focus::Dir::Left,
            FocusDir::Right => $crate::__focus::Dir::Right,
        };
        let focus = ui.global::<Focus>();
        let w = ui.as_weak();
        focus.on_step({
            let w = w.clone();
            move |d| w.upgrade().is_some_and(|ui| $crate::__focus::step(ui.window(), dir(d)))
        });
        focus.on_settle({
            let w = w.clone();
            move || {
                if let Some(ui) = w.upgrade() {
                    $crate::__focus::settle_soon(ui.window());
                }
            }
        });
        focus.on_enter({
            let w = w.clone();
            move |d| {
                if let Some(ui) = w.upgrade() {
                    $crate::__focus::enter(ui.window(), dir(d));
                }
            }
        });
        $crate::__focus::install_hook();
        $crate::__winit(ui.window());
        $crate::__focus::register(
            ui.window(),
            tv,
            move |v| {
                if let Some(ui) = w.upgrade() {
                    ui.global::<Focus>().set_visible(v);
                }
            },
            $back,
        );
        let h = ui.as_weak();
        $crate::__focus::set_hold(ui.window(), move |v| {
            if let Some(ui) = h.upgrade() {
                ui.global::<Focus>().set_hold(v);
            }
        });
    }};
}

/// Back with nothing left to go back to in an app: the shell goes to the app that opened it, or
/// home.
pub fn shell_back() {
    taunus_core::control::send("back");
}

/// The winit hook of taunus-focus (remote keys, touch), for apps built with the `winit` feature.
#[doc(hidden)]
pub fn __winit(_w: &slint::Window) {
    #[cfg(feature = "winit")]
    taunus_focus::winit::install(_w);
}
