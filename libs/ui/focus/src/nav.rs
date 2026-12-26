//! Moving focus: spatial steps, default focus and restore, Tab order, panes, scrolling.
use crate::pick::{self, Rect};
use crate::scroll::{flickable_of, scroll, scroll_from};
use crate::tree::{self, Scan};
use crate::{state, Dir};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::{FocusReason, ScrollBehavior};
use i_slint_core::window::WindowInner;

pub fn focused(w: &slint::Window) -> Option<ItemRc> {
    WindowInner::from_pub(w).focus_item.borrow().upgrade()
}

/// Notes focus changes the engine did not make (taps, `.focus()`): the old focus goes to the history.
pub fn observe(w: &slint::Window, scan: Option<&Scan>) {
    let Some(f) = focused(w) else { return };
    let stop = scan.and_then(|s| s.stop_of(&f)).map(|i| scan.unwrap().stops[i].item.clone());
    state::with(w, |s| {
        let last = s.last.upgrade();
        if last.as_ref() != Some(&f) && stop.as_ref().is_none_or(|st| last.as_ref() != Some(st)) {
            if let Some(l) = last {
                s.push_history(&l);
            }
            s.last = stop.as_ref().unwrap_or(&f).downgrade();
        }
        if let Some(st) = &stop {
            s.last_rect = Some(tree::rect(st));
        }
    });
}

/// Give `item` the focus and scroll it into view.
pub fn focus(w: &slint::Window, item: &ItemRc, instant: bool) {
    let reason =
        if tree::text_input(item) { FocusReason::Programmatic } else { FocusReason::TabNavigation };
    let old = focused(w);
    WindowInner::from_pub(w).set_focus_item(item, true, reason);
    state::with(w, |s| {
        if let Some(l) = s.last.upgrade().or(old) {
            if l != *item {
                s.push_history(&l);
            }
        }
        s.last = item.downgrade();
        s.last_rect = Some(tree::rect(item));
    });
    reveal(item, instant);
}

/// Scroll the stop's `focus-reveal` element (the stop with a margin) into view, else the stop.
pub fn reveal(item: &ItemRc, instant: bool) {
    fn find(i: &ItemRc) -> Option<ItemRc> {
        tree::children(i).find_map(|c| if tree::marks(&c).reveal { Some(c) } else { find(&c) })
    }
    let b = if instant { ScrollBehavior::Instant } else { ScrollBehavior::Smooth };
    find(item).unwrap_or_else(|| item.clone()).try_scroll_into_visible(b);
}

/// The focus is on a stop of the topmost trap.
fn valid(w: &slint::Window, scan: &Scan, scope: &[usize]) -> bool {
    focused(w).and_then(|f| scan.stop_of(&f)).is_some_and(|i| scope.contains(&i))
}

/// The default stop of the scope: a `focus-default` (itself, or its first stop), a selected stop, the first stop.
fn default_of(scan: &Scan, scope: &[usize], within: Option<&ItemRc>) -> Option<usize> {
    let scope: Vec<usize> = scope
        .iter()
        .copied()
        .filter(|&i| within.is_none_or(|a| tree::within(&scan.stops[i].item, a)))
        .collect();
    for d in &scan.defaults {
        if let Some(&i) = scope.iter().find(|&&i| tree::within(&scan.stops[i].item, d)) {
            return Some(i);
        }
    }
    scope.iter().copied().find(|&i| tree::selected(&scan.stops[i].item)).or(scope.first().copied())
}

/// Where focus lands on coming into group `g`: its selected stop, the one used last, its default.
fn entry(w: &slint::Window, scan: &Scan, scope: &[usize], g: &ItemRc) -> Option<usize> {
    let inside: Vec<usize> =
        scope.iter().copied().filter(|&i| tree::within(&scan.stops[i].item, g)).collect();
    let history = state::with(w, |s| s.history.clone()).unwrap_or_default();
    inside
        .iter()
        .copied()
        .find(|&i| tree::selected(&scan.stops[i].item))
        .or_else(|| {
            history
                .iter()
                .filter_map(|h| h.upgrade())
                .find_map(|h| scan.stop_of(&h).filter(|i| inside.contains(i)))
        })
        .or_else(|| default_of(scan, &inside, None))
}

/// Make sure the focus is somewhere sensible (see the README of the crate for the order).
pub fn settle(w: &slint::Window) {
    let scan = Scan::of(w);
    observe(w, Some(&scan));
    let scope = scan.scope();
    let trap = scan.trap().cloned();
    let trap_changed = state::with(w, |s| {
        let changed = s.last_trap.upgrade() != trap;
        s.last_trap = trap.as_ref().map(|t| t.downgrade()).unwrap_or_default();
        changed
    })
    .unwrap_or(false);
    if valid(w, &scan, &scope) {
        return;
    }
    let f = focused(w);
    // a container took the focus (a page that opened): its first stop, once it is reachable
    if let Some(f) = f
        .as_ref()
        .filter(|f| trap.as_ref().is_none_or(|t| tree::within(f, t)) && tree::reachable(w, f))
    {
        if scan.stop_of(f).is_none() {
            if let Some(i) = default_of(&scan, &scope, Some(f)) {
                focus(w, &scan.stops[i].item.clone(), false);
            }
            return; // still sliding in: try again later
        }
    }
    if scope.is_empty() {
        return;
    }
    let (destroyed, last_rect, history) =
        state::with(w, |s| (s.last.upgrade().is_none(), s.last_rect, s.history.clone()))
            .unwrap_or_default();
    // the focused row went away (a list changed): its neighbour
    if destroyed && !trap_changed {
        if let Some(r) = last_rect {
            let rects: Vec<Rect> = scope.iter().map(|&i| scan.stops[i].rect).collect();
            if let Some(j) = pick::nearest(r, &rects) {
                return focus(w, &scan.stops[scope[j]].item.clone(), true);
            }
        }
    }
    for h in history.iter().filter_map(|h| h.upgrade()) {
        if let Some(i) = scan.stop_of(&h).filter(|i| scope.contains(i)) {
            return focus(w, &scan.stops[i].item.clone(), false);
        }
    }
    if let Some(i) = default_of(&scan, &scope, None) {
        focus(w, &scan.stops[i].item.clone(), false);
    }
}

/// Forget the history and go to the default stop.
pub fn reset(w: &slint::Window) {
    state::with(w, |s| {
        s.history.clear();
        s.last = Default::default();
    });
    let scan = Scan::of(w);
    if let Some(i) = default_of(&scan, &scan.scope(), None) {
        focus(w, &scan.stops[i].item.clone(), true);
        state::with(w, |s| s.history.clear());
    }
}

/// Move one step; scroll when there is nothing more in that direction. False: nothing happened.
pub fn step(w: &slint::Window, d: Dir, instant: bool) -> bool {
    let scan = Scan::of(w);
    observe(w, Some(&scan));
    let scope = scan.scope();
    let f = focused(w);
    let from = f.as_ref().and_then(|f| scan.stop_of(f));
    let src = match from {
        Some(i) if scope.contains(&i) => scan.stops[i].rect,
        _ => {
            settle(w);
            return true;
        }
    };
    let cands: Vec<usize> = scope.iter().copied().filter(|&i| Some(i) != from).collect();
    let rects: Vec<Rect> = cands.iter().map(|&i| scan.stops[i].rect).collect();
    if let Some(j) = pick::pick(src, d, &rects) {
        let mut to = cands[j];
        if let Some(g) = f.as_ref().and_then(|f| tree::entered_group(&scan.stops[to].item, f)) {
            to = entry(w, &scan, &scope, &g).unwrap_or(to);
        }
        focus(w, &scan.stops[to].item.clone(), instant);
        return true;
    }
    f.is_some_and(|f| scroll_from(&f, d, 0.5, instant))
}

/// Tab / Shift-Tab: reading order inside the topmost trap, wrapping.
pub fn tab(w: &slint::Window, back: bool) {
    let scan = Scan::of(w);
    observe(w, Some(&scan));
    let scope = scan.scope();
    if scope.is_empty() {
        return;
    }
    let pos =
        focused(w).and_then(|f| scan.stop_of(&f)).and_then(|i| scope.iter().position(|&s| s == i));
    let n = scope.len();
    let next = match (pos, back) {
        (Some(p), false) => (p + 1) % n,
        (Some(p), true) => (p + n - 1) % n,
        (None, false) => 0,
        (None, true) => n - 1,
    };
    focus(w, &scan.stops[scope[next]].item.clone(), false);
}

/// PageUp / PageDown: scroll a page, then focus the first stop in view.
pub fn page(w: &slint::Window, up: bool) {
    let Some(f) = focused(w) else { return settle(w) };
    let d = if up { Dir::Up } else { Dir::Down };
    let Some(fl) = flickable_of(&f, d) else { return };
    scroll(&fl, d, 0.9, true);
    let view = tree::rect(&fl);
    let scan = Scan::of(w);
    let scope = scan.scope();
    let first = scope.iter().copied().find(|&i| {
        let r = scan.stops[i].rect;
        tree::within(&scan.stops[i].item, &fl)
            && r.y >= view.y - 0.5
            && r.y + r.h <= view.y + view.h + 0.5
    });
    if let Some(i) = first {
        focus(w, &scan.stops[i].item.clone(), true);
    }
}

/// Back inside a `focus-pane`: to the selected stop outside it, else where the focus came from. False: not
/// in a pane.
pub fn leave_pane(w: &slint::Window) -> bool {
    let Some(f) = focused(w) else { return false };
    let mut pane = None;
    let mut cur = Some(f.clone());
    while let Some(c) = cur {
        if tree::marks(&c).pane {
            pane = Some(c.clone());
            break;
        }
        cur = tree::parent(&c);
    }
    let Some(pane) = pane else { return false };
    let scan = Scan::of(w);
    let scope = scan.scope();
    let outside: Vec<usize> =
        scope.iter().copied().filter(|&i| !tree::within(&scan.stops[i].item, &pane)).collect();
    if outside.is_empty() {
        return false;
    }
    let history = state::with(w, |s| s.history.clone()).unwrap_or_default();
    let target = outside
        .iter()
        .copied()
        .find(|&i| tree::selected(&scan.stops[i].item))
        .or_else(|| {
            history
                .iter()
                .filter_map(|h| h.upgrade())
                .find_map(|h| scan.stop_of(&h).filter(|i| outside.contains(i)))
        })
        .or_else(|| {
            let rects: Vec<Rect> = outside.iter().map(|&i| scan.stops[i].rect).collect();
            pick::nearest(tree::rect(&f), &rects).map(|j| outside[j])
        });
    match target {
        Some(i) => {
            focus(w, &scan.stops[i].item.clone(), false);
            true
        }
        None => false,
    }
}
