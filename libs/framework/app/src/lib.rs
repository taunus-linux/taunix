//! The framework for Taunus apps. An app writes a window (Slint) and an entrypoint; this crate does the rest:
//! language, app ID, form factor, focus engine and keys, on-screen keyboard, the wallpaper's colours, devtools.
//!
//! ```ignore
//! // src/main.rs
//! taunus_app::main!(Hello, HelloWindow);
//!
//! struct Hello;
//! impl taunus_app::App for Hello {
//!     type Window = HelloWindow;
//!     fn create(ui: &HelloWindow, _cx: &taunus_app::Context) -> Self {
//!         ui.on_greet(|| println!("hello"));
//!         Hello
//!     }
//! }
//! ```
//!
//! The app's `build.rs` is `taunus_app_build::compile();` and its Cargo.toml has `[package.metadata.taunus]`
//! (see `docs/APPS.md`). The window's Slint file imports the design system with
//! `import { Page, Button } from "@taunus/index.slint";`.
pub use serde_json::{self, json};
pub use slint::*;
pub use taunus_i18n::{t, tn};

pub mod state;

#[doc(hidden)]
pub use taunus_core as __core;
#[doc(hidden)]
pub use taunus_devtools as __devtools;
#[doc(hidden)]
pub use taunus_i18n as __i18n;
#[doc(hidden)]
pub use taunus_theme as __theme;

/// `TAUNUS_SHOT`, when the framework is built with the `shot` feature (else never active).
#[doc(hidden)]
pub struct __Shot(#[cfg(feature = "shot")] Option<taunus_theme::shot::Shot>);

impl __Shot {
    pub fn begin() -> __Shot {
        __Shot(
            #[cfg(feature = "shot")]
            taunus_theme::shot::begin(),
        )
    }

    pub fn active(&self) -> bool {
        #[cfg(feature = "shot")]
        return self.0.is_some();
        #[cfg(not(feature = "shot"))]
        false
    }

    pub fn take(&self) -> Result<(), String> {
        #[cfg(feature = "shot")]
        if let Some(s) = &self.0 {
            return s.take();
        }
        Ok(())
    }
}

/// What the framework tells the app about itself.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    /// The manifest's `app-id`.
    pub app_id: &'static str,
}

impl Context {
    #[doc(hidden)]
    pub fn new(app_id: &'static str) -> Context {
        Context { app_id }
    }

    /// The screen is a TV driven by a remote (the UI adapts by itself; this is for the rare app that must know).
    pub fn is_tv(&self) -> bool {
        taunus_core::form::form_factor() == taunus_core::form::FormFactor::Tv
    }
}

/// An app: one window and what it does. The framework creates the window, sets everything up, calls
/// [`App::create`] once on the UI thread and runs the event loop; the returned value lives until the app ends.
pub trait App: Sized + 'static {
    /// The window component (the one `main!` is given).
    type Window: ComponentHandle + 'static;

    fn create(ui: &Self::Window, cx: &Context) -> Self;

    /// What to keep when the shell ends the app (it comes back with it from Recents): saved on SIGTERM and every
    /// few seconds when it changed, so keep it small and quick. None: nothing to keep.
    ///
    /// ```ignore
    /// fn save_state(&self, ui: &HelloWindow) -> Option<taunus_app::serde_json::Value> {
    ///     Some(taunus_app::json!({ "page": ui.get_page() }))
    /// }
    /// ```
    fn save_state(&self, _ui: &Self::Window) -> Option<serde_json::Value> {
        None
    }

    /// Started again from Recents: what `save_state` gave last (right after `create`).
    fn restore_state(&mut self, _ui: &Self::Window, _state: serde_json::Value) {}
}

/// The program: `taunus_app::main!(AppType, WindowType);` at the root of `src/main.rs`.
///
/// Includes the generated UI code (`slint::include_modules!()`), loads the texts of `lang/` and defines `main`.
/// Needs `taunus_app_build::compile()` in `build.rs`.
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

            // the wallpaper's colours: computed off the UI thread, applied when ready (a shot keeps the defaults)
            let size = ui.window().size();
            let size = if size.width > 0 && size.height > 0 {
                (size.width as usize, size.height as usize)
            } else {
                (1280, 800)
            };
            let weak = ui.as_weak();
            if !shot.active() {
                ::std::thread::spawn(move || {
                    if let Ok(look) = $crate::__theme::Look::current(size) {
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
