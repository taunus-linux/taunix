//! One theme for every Taunus Slint app.
//!
//! - **Slint side** (`slint/`): the design system. An app imports it with
//!   `import { Theme, Button, ListGroup, ... } from "@taunus/index.slint";` after its build.rs
//!   compiled with [`build::compile`] (feature `build`), which maps `@taunus` to that folder.
//! - **Rust side**: [`Look`] is the colours + wallpaper + text size, computed once from the
//!   wallpaper and settings. [`apply!`] copies it into an app's generated `Theme` global (Slint
//!   globals exist once per window component, so a program with several windows applies it to each
//!   of them).
//!
//! Changing a token (colour, radius, type scale) is therefore one edit in `slint/theme.slint`;
//! changing how colours are derived from the wallpaper is one edit in `taunus-wallpaper`.
mod attach;
pub mod fade;
mod language;
mod look;
#[cfg(feature = "shot")]
pub mod shot;

#[cfg(feature = "build")]
pub mod build;

pub use attach::{__winit, shell_back};
pub use language::follow_language;
pub use look::Look;

/// Folder with the `.slint` files of the design system.
pub const SLINT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/slint");

#[doc(hidden)]
pub use slint as __slint;
#[doc(hidden)]
pub use taunus_core as __core;
#[doc(hidden)]
pub use taunus_focus as __focus;
#[doc(hidden)]
pub use taunus_wallpaper as __wp;

/// Colour tokens, text size, animations and font of a [`Look`] into a `Theme` global:
/// `taunus_theme::apply!(ui.global::<Theme>(), &look)`. The wallpaper images are set too when the
/// look has them. Needs the UI thread (it creates Slint images).
#[macro_export]
macro_rules! apply {
    ($theme:expr, $look:expr) => {{
        let (t, look): (_, &$crate::Look) = (&$theme, $look);
        $crate::apply_colours!(t, &look.scheme);
        t.set_text_scale(look.text_scale);
        t.set_animations(look.animations);
        t.set_font(look.font.into());
        if let Some((sharp, blur)) = look.images() {
            t.set_wallpaper_text_dim(look.text_dim);
            t.set_wallpaper(sharp);
            t.set_wallpaper_blur(blur);
        }
    }};
}

/// Only the colour tokens of a `Scheme` (what [`fade::fade_scheme`] steps through).
#[macro_export]
macro_rules! apply_colours {
    ($theme:expr, $scheme:expr) => {{
        let (t, s): (_, &$crate::__wp::Scheme) = (&$theme, $scheme);
        let c = $crate::Look::color;
        t.set_accent(c(s.accent));
        t.set_on_accent(c(s.on_accent));
        t.set_background(c(s.background));
        t.set_surface(c(s.surface));
        t.set_surface_high(c(s.surface_high));
    }};
}

/// Keep the `Theme` global of a window up to date with the on-screen keyboard, so its text fields
/// can move out of the way (`TextField` does it by itself). Call once per window after it is
/// created: `taunus_theme::watch_keyboard!(ui)`; `Theme` must be in scope.
#[macro_export]
macro_rules! watch_keyboard {
    ($ui:expr) => {{
        let weak = $crate::__slint::ComponentHandle::as_weak(&$ui);
        let last = ::std::cell::Cell::new(None::<Option<$crate::__core::keyboard::Rect>>);
        let timer = $crate::__slint::Timer::default();
        timer.start(
            $crate::__slint::TimerMode::Repeated,
            ::std::time::Duration::from_millis(60),
            move || {
                let now = $crate::__core::keyboard::current();
                if last.replace(Some(now)) == Some(now) {
                    return;
                }
                if let Some(ui) = weak.upgrade() {
                    let r = now.unwrap_or_default();
                    let t = $crate::__slint::ComponentHandle::global::<Theme>(&ui);
                    t.set_keyboard_x(r.x);
                    t.set_keyboard_y(r.y);
                    t.set_keyboard_w(r.w);
                    t.set_keyboard_h(r.h);
                }
            },
        );
        // lives as long as the program
        ::std::boxed::Box::leak(::std::boxed::Box::new(timer));
    }};
}

/// Only the text size (Settings > Display changes it live).
#[macro_export]
macro_rules! apply_text_scale {
    ($theme:expr, $scale:expr) => {
        $theme.set_text_scale($scale)
    };
}

/// Only the UI font family (Settings > Display changes it live).
#[macro_export]
macro_rules! apply_font {
    ($theme:expr, $font:expr) => {
        $theme.set_font(::std::convert::Into::into($font))
    };
}

/// Only the global transition animations switch (Settings > Display changes it live).
#[macro_export]
macro_rules! apply_animations {
    ($theme:expr, $on:expr) => {
        $theme.set_animations($on)
    };
}
