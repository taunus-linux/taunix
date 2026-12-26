//! Smooth changes of the theme: colours blend to a new scheme, the wallpaper cross-fades.
//!
//! Slint globals cannot animate their properties, so a timer on the UI thread steps the values.
//! State lives per thread (the UI thread), which is where all of this runs.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use taunus_wallpaper::{Rgb, Scheme};

/// How long the colours take to blend.
pub const COLOURS: Duration = Duration::from_millis(450);
/// How long the old wallpaper takes to fade into the new one.
pub const WALLPAPER: Duration = Duration::from_millis(600);

thread_local! {
    static TWEENS: RefCell<HashMap<&'static str, slint::Timer>> = RefCell::new(HashMap::new());
    /// the colours on screen now, and where a running blend is heading
    static SHOWN: RefCell<Option<Scheme>> = const { RefCell::new(None) };
    static TARGET: RefCell<Option<Scheme>> = const { RefCell::new(None) };
}

/// Ease in and out (cubic).
fn ease(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Call `step` every frame for `dur` with the eased progress 0..=1 (the last call gets exactly 1).
/// A new tween under the same `key` replaces a running one.
pub fn tween(key: &'static str, dur: Duration, mut step: impl FnMut(f32) + 'static) {
    if dur.is_zero() || !taunus_core::settings::Settings::load().animations() {
        TWEENS.with(|m| {
            if let Some(t) = m.borrow_mut().remove(key) {
                t.stop();
            }
        });
        step(1.0);
        return;
    }
    let start = Instant::now();
    let step = Rc::new(RefCell::new(step));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
        let t = (start.elapsed().as_secs_f32() / dur.as_secs_f32()).min(1.0);
        (step.borrow_mut())(ease(t));
        if t >= 1.0 {
            TWEENS.with(|m| {
                if let Some(t) = m.borrow().get(key) {
                    t.stop();
                }
            });
        }
    });
    TWEENS.with(|m| m.borrow_mut().insert(key, timer));
}

fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// The scheme `t` of the way from `a` to `b`.
pub fn mix(a: &Scheme, b: &Scheme, t: f32) -> Scheme {
    Scheme {
        accent: mix_rgb(a.accent, b.accent, t),
        // text on the accent flips between dark and light: switch halfway instead of passing grey
        on_accent: if t < 0.5 { a.on_accent } else { b.on_accent },
        background: mix_rgb(a.background, b.background, t),
        surface: mix_rgb(a.surface, b.surface, t),
        surface_high: mix_rgb(a.surface_high, b.surface_high, t),
    }
}

/// Blend the colours on screen to `to`; `apply` puts a scheme into the app's Theme global(s) (use
/// [`apply_colours!`](crate::apply_colours)); it always runs from the event loop, never inside this call.
/// The first call of a program applies without blending.
pub fn fade_scheme(to: Scheme, apply: impl Fn(&Scheme) + 'static) {
    if TARGET.with(|t| t.borrow().as_ref() == Some(&to)) {
        return;
    }
    TARGET.with(|t| *t.borrow_mut() = Some(to.clone()));
    let Some(from) = SHOWN.with(|s| s.borrow().clone()) else {
        // from the event loop, like every later step: the caller may hold state `apply` needs
        SHOWN.with(|s| *s.borrow_mut() = Some(to.clone()));
        slint::Timer::single_shot(Duration::ZERO, move || apply(&to));
        return;
    };
    tween("colours", COLOURS, move |t| {
        let s = mix(&from, &to, t);
        apply(&s);
        SHOWN.with(|v| *v.borrow_mut() = Some(s));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_ends_and_middle() {
        let a = taunus_wallpaper::scheme_of(1);
        let b = taunus_wallpaper::scheme_of(2);
        assert_eq!(mix(&a, &b, 0.0), a);
        assert_eq!(mix(&a, &b, 1.0), b);
        let m = mix(&a, &b, 0.5);
        assert!((m.accent[0] - (a.accent[0] + b.accent[0]) / 2.0).abs() < 1e-6);
        assert_eq!((ease(0.0), ease(1.0)), (0.0, 1.0));
        assert!((ease(0.5) - 0.5).abs() < 1e-6);
    }
}
