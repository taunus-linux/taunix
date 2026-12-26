//! `main!` and the plain functions it calls.

/// The size to render the wallpaper for, before the window has one of its own.
const FALLBACK_SIZE: (usize, usize) = (1280, 800);

#[doc(hidden)]
pub fn __window_size(size: slint::PhysicalSize) -> (usize, usize) {
    if size.width > 0 && size.height > 0 {
        (size.width as usize, size.height as usize)
    } else {
        FALLBACK_SIZE
    }
}

/// The wallpaper's colours, or why not on stderr (the window then keeps the default ones).
#[doc(hidden)]
pub fn __look_or_log<T>(look: std::io::Result<T>) -> Option<T> {
    look.map_err(|e| eprintln!("taunus-app: wallpaper colours: {e}")).ok()
}

/// The program: `taunus_app::main!(AppType, WindowType);` at the root of `src/main.rs`.
///
/// Includes the generated UI code (`slint::include_modules!()`), loads the texts of `lang/` and
/// defines `main`. Needs `taunus_app_build::compile()` in `build.rs`.
#[macro_export]
macro_rules! main {
    ($app:ty, $window:ident) => {
        // the generated UI code names `slint::...`
        extern crate taunus_app as slint;
        $crate::__i18n::load!();
        slint::include_modules!();

        fn main() -> ::std::result::Result<(), ::std::boxed::Box<dyn ::std::error::Error>> {
            use $crate::ComponentHandle as _;
            // before any thread exists: SIGTERM waits for the handler (save the state, exit)
            $crate::state::__on_terminate();
            let shot = $crate::__Shot::begin();
            let ui = $window::new()?;
            $crate::__theme::follow_language();
            $crate::set_xdg_app_id(env!("TAUNUS_APP_ID"))?;
            $crate::__theme::attach!(ui);

            // the wallpaper's colours: computed off the UI thread, applied when ready
            // (a shot keeps the defaults)
            let size = $crate::__window_size(ui.window().size());
            let weak = ui.as_weak();
            if !shot.active() {
                ::std::thread::spawn(move || {
                    let look = $crate::__theme::Look::current(size);
                    if let Some(look) = $crate::__look_or_log(look) {
                        let _ = weak.upgrade_in_event_loop(move |ui| {
                            $crate::__theme::apply!(ui.global::<Theme>(), &look)
                        });
                    }
                });
            }

            let cx = $crate::Context::new(env!("TAUNUS_APP_ID"));
            let app = ::std::rc::Rc::new(::std::cell::RefCell::new(<$app as $crate::App>::create(
                &ui, &cx,
            )));
            if $crate::__core::lifecycle::restoring() {
                if let Some(v) = $crate::__core::lifecycle::load_state(cx.app_id) {
                    $crate::App::restore_state(&mut *app.borrow_mut(), &ui, v);
                }
            }
            let (weak, kept) = (ui.as_weak(), app.clone());
            $crate::state::__keep(cx.app_id, move || {
                weak.upgrade().and_then(|ui| $crate::App::save_state(&*kept.borrow(), &ui))
            });

            if shot.active() {
                ui.show()?;
                return shot.take().map_err(::std::convert::Into::into);
            }
            $crate::__devtools::register("main", &ui);
            $crate::__devtools::serve(env!("CARGO_PKG_NAME"));
            ui.run()?;
            Ok(())
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_look_is_dropped_and_a_good_one_kept() {
        assert_eq!(__look_or_log(Ok(1)), Some(1));
        assert_eq!(__look_or_log::<u8>(Err(std::io::Error::other("broken"))), None);
    }

    #[test]
    fn a_window_without_a_size_gets_the_fallback() {
        assert_eq!(__window_size(slint::PhysicalSize::new(0, 600)), FALLBACK_SIZE);
        assert_eq!(__window_size(slint::PhysicalSize::new(800, 600)), (800, 600));
    }
}
