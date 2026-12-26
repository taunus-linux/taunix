//! Scrolling the Flickable around the focus when there is nothing more to focus that way, and by
//! pages.
use crate::{tree, Dir};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::Flickable;
use i_slint_core::lengths::LogicalLength;
use std::time::Duration;

/// The nearest Flickable around `item` that can still scroll towards `d`.
pub fn flickable_of(item: &ItemRc, d: Dir) -> Option<ItemRc> {
    let mut cur = tree::parent(item);
    while let Some(c) = cur {
        if range(&c, d).is_some_and(|(cur, min)| match d {
            Dir::Down | Dir::Right => cur > min + 0.5,
            Dir::Up | Dir::Left => cur < -0.5,
        }) {
            return Some(c);
        }
        cur = tree::parent(&c);
    }
    None
}

/// The Flickable's offset along `d`'s axis and its lowest value (offsets are 0 or negative).
fn range(item: &ItemRc, d: Dir) -> Option<(f32, f32)> {
    let f = item.downcast::<Flickable>()?;
    let f = f.as_pin_ref();
    let g = item.geometry();
    Some(match d {
        Dir::Up | Dir::Down => {
            let content = Flickable::FIELD_OFFSETS.content_height().apply_pin(f).get().get();
            (
                Flickable::FIELD_OFFSETS.content_y().apply_pin(f).get().get(),
                (g.size.height - content).min(0.0),
            )
        }
        Dir::Left | Dir::Right => {
            let content = Flickable::FIELD_OFFSETS.content_width().apply_pin(f).get().get();
            (
                Flickable::FIELD_OFFSETS.content_x().apply_pin(f).get().get(),
                (g.size.width - content).min(0.0),
            )
        }
    })
}

pub fn scroll_from(item: &ItemRc, d: Dir, frac: f32, instant: bool) -> bool {
    flickable_of(item, d).is_some_and(|f| scroll(&f, d, frac, instant))
}

thread_local! {
    static SCROLL: slint::Timer = slint::Timer::default();
}

/// Scroll the Flickable by `frac` of its size towards `d`.
pub fn scroll(fl: &ItemRc, d: Dir, frac: f32, instant: bool) -> bool {
    let Some((from, min)) = range(fl, d) else { return false };
    let g = fl.geometry();
    let size = if matches!(d, Dir::Up | Dir::Down) { g.size.height } else { g.size.width };
    let sign = if matches!(d, Dir::Down | Dir::Right) { -1.0 } else { 1.0 };
    let to = (from + sign * size * frac).clamp(min, 0.0);
    if (to - from).abs() < 0.5 {
        return false;
    }
    let set = move |fl: &ItemRc, v: f32| {
        if let Some(f) = fl.downcast::<Flickable>() {
            let f = f.as_pin_ref();
            let p = if matches!(d, Dir::Up | Dir::Down) {
                Flickable::FIELD_OFFSETS.content_y()
            } else {
                Flickable::FIELD_OFFSETS.content_x()
            };
            p.apply_pin(f).set(LogicalLength::new(v));
        }
    };
    if instant {
        set(fl, to);
        return true;
    }
    let weak = fl.downgrade();
    let start = std::time::Instant::now();
    const ANIMATION_SECS: f32 = 0.24;
    SCROLL.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            let p = (start.elapsed().as_secs_f32() / ANIMATION_SECS).min(1.0);
            let e = 1.0 - (1.0 - p).powi(3);
            if let Some(fl) = weak.upgrade() {
                set(&fl, from + (to - from) * e);
            }
            if p >= 1.0 {
                SCROLL.with(|t| t.stop());
            }
        })
    });
    true
}
