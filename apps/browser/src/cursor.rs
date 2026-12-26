//! The arrow on TV: a remote has no pointer, so the D-pad moves one over the page. Held, it speeds
//! up; pushed against an edge it scrolls the page. OK taps where it points (held while moving:
//! drags), Back goes back a page. Up at the top of a page that no longer scrolls lets the focus
//! leave for the toolbar.
use crate::WebView;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(16);
/// px/s when a key goes down, and how much faster per second held, up to MAX
const START: f32 = 320.0;
const ACCEL: f32 = 1300.0;
const MAX: f32 = 1500.0;
/// how much page an edge push scrolls per pixel the arrow would have moved past it
const SCROLL: f32 = 2.0;
/// Up at the top: the page counts as stuck when no frame came for this long after scrolling up
const STUCK: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
}

fn dir(text: &str) -> Option<Dir> {
    Some(match text {
        "\u{F700}" => Dir::Up,
        "\u{F701}" => Dir::Down,
        "\u{F702}" => Dir::Left,
        "\u{F703}" => Dir::Right,
        _ => return None,
    })
}

/// Speed after `held` seconds.
pub fn speed(held: f32) -> f32 {
    (START + ACCEL * held).min(MAX)
}

/// Move `p` by `d` inside `0..size`: the new position and what is left over past the edges.
pub fn step(p: (f32, f32), d: (f32, f32), size: (f32, f32)) -> ((f32, f32), (f32, f32)) {
    let clamp = |v: f32, m: f32| v.clamp(0.0, (m - 1.0).max(0.0));
    let n = (clamp(p.0 + d.0, size.0), clamp(p.1 + d.1, size.1));
    (n, (p.0 + d.0 - n.0, p.1 + d.1 - n.1))
}

struct Inner {
    view: WebView,
    show: Box<dyn Fn(f32, f32)>,
    pos: Cell<(f32, f32)>,
    size: Cell<(f32, f32)>,
    held: RefCell<Vec<Dir>>,
    since: Cell<Instant>,
    ok: Cell<bool>,
    can_back: Cell<bool>,
    frames: Cell<u64>,
    /// when scrolling up at the top began to show no effect, and the frame count then
    up_scroll: Cell<Option<(Instant, u64)>>,
    timer: slint::Timer,
}

/// The arrow of one WebView. `show(x, y)` draws it.
#[derive(Clone)]
pub struct Cursor(Rc<Inner>);

impl Cursor {
    pub fn new(view: WebView, show: impl Fn(f32, f32) + 'static) -> Cursor {
        Cursor(Rc::new(Inner {
            view,
            show: Box::new(show),
            pos: Cell::new((-1.0, -1.0)),
            size: Cell::new((0.0, 0.0)),
            held: RefCell::default(),
            since: Cell::new(Instant::now()),
            ok: Cell::new(false),
            can_back: Cell::new(false),
            frames: Cell::new(0),
            up_scroll: Cell::new(None),
            timer: slint::Timer::default(),
        }))
    }

    pub fn resized(&self, w: f32, h: f32) {
        let s = &self.0;
        s.size.set((w, h));
        let p = s.pos.get();
        let p = if p.0 < 0.0 { (w / 2.0, h / 2.0) } else { step(p, (0.0, 0.0), (w, h)).0 };
        s.pos.set(p);
        (s.show)(p.0, p.1);
    }

    pub fn frame(&self) {
        self.0.frames.set(self.0.frames.get() + 1);
    }

    pub fn history(&self, back: bool) {
        self.0.can_back.set(back);
    }

    /// A key while the page has the focus; false: not for the arrow (the focus moves on, or Back
    /// goes up).
    pub fn key(&self, text: &str, pressed: bool, repeat: bool) -> bool {
        let s = &self.0;
        if let Some(d) = dir(text) {
            if !pressed {
                s.held.borrow_mut().retain(|h| *h != d);
                return true;
            }
            if repeat || s.held.borrow().contains(&d) {
                return true;
            }
            if d == Dir::Up && s.pos.get().1 <= 0.0 && self.stuck_at_top() {
                s.up_scroll.set(None);
                return false;
            }
            s.held.borrow_mut().push(d);
            s.since.set(Instant::now());
            self.tick();
            if !s.timer.running() {
                let me = self.clone();
                s.timer.start(slint::TimerMode::Repeated, TICK, move || me.tick());
            }
            return true;
        }
        let (x, y) = s.pos.get();
        match text {
            "\n" | "\r" => {
                if repeat {
                    return true;
                }
                // a tap where the arrow points (held while moving: a drag)
                s.ok.set(pressed);
                s.view.pointer(if pressed { 0 } else { 1 }, 0, x, y);
                true
            }
            "\u{1b}" => {
                if !s.can_back.get() {
                    return false; // the app's Back
                }
                if pressed && !repeat {
                    s.view.back();
                }
                true
            }
            _ => {
                s.view.key(text, pressed);
                true
            }
        }
    }

    fn stuck_at_top(&self) -> bool {
        let s = &self.0;
        s.up_scroll.get().is_some_and(|(t, f)| f == s.frames.get() && t.elapsed() >= STUCK)
    }

    fn tick(&self) {
        let s = &self.0;
        let held = s.held.borrow().clone();
        if held.is_empty() {
            s.timer.stop();
            return;
        }
        let v = speed(s.since.get().elapsed().as_secs_f32()) * TICK.as_secs_f32();
        let mut d = (0.0, 0.0);
        for h in held {
            match h {
                Dir::Up => d.1 -= v,
                Dir::Down => d.1 += v,
                Dir::Left => d.0 -= v,
                Dir::Right => d.0 += v,
            }
        }
        let (p, over) = step(s.pos.get(), d, s.size.get());
        s.pos.set(p);
        (s.show)(p.0, p.1);
        s.view.pointer(if s.ok.get() { 2 } else { 4 }, 0, p.0, p.1);
        if over != (0.0, 0.0) {
            // past the edge: the page moves instead (Slint's sign: positive = content down)
            s.view.scroll(p.0, p.1, -over.0 * SCROLL, -over.1 * SCROLL);
        }
        // Up at the top: notice when scrolling stops having an effect
        if over.1 < 0.0 {
            if s.up_scroll.get().is_none_or(|(_, f)| f != s.frames.get()) {
                s.up_scroll.set(Some((Instant::now(), s.frames.get())));
            }
        } else if p.1 > 0.0 {
            s.up_scroll.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_and_overflows() {
        assert_eq!(step((10.0, 10.0), (5.0, -20.0), (100.0, 50.0)), ((15.0, 0.0), (0.0, -10.0)));
        assert_eq!(step((98.0, 49.0), (10.0, 10.0), (100.0, 50.0)), ((99.0, 49.0), (9.0, 10.0)));
        assert_eq!(speed(0.0), START);
        assert_eq!(speed(10.0), MAX);
    }

    #[test]
    fn arrow_keys() {
        assert_eq!(dir("\u{F700}"), Some(Dir::Up));
        assert_eq!(dir("a"), None);
    }
}
