//! Recents by keys. The cards are drawn from Rust, so the focus engine is not used here: the stage
//! surface's key handler (keys.rs) brings every key, and this keeps its own focus (a card, its
//! close button, or the row below).
use super::{Mode, Stage, PITCH};
use crate::*;
use taunus_focus::Dir;
use taunus_wl::{KeyEv, KeyKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RecentsFocus {
    /// the i-th card still there, or its close button
    Card(usize),
    Close(usize),
    /// "Clear all", the screenshot button
    #[default]
    Clear,
    Shot,
}
use RecentsFocus as F;

/// Where an arrow goes, with `live` cards and card `mid` in the middle of the carousel.
pub fn moved(f: F, d: Dir, live: usize, mid: usize) -> F {
    let last = live.saturating_sub(1);
    match (f, d) {
        _ if live == 0 => f,
        (F::Card(i), Dir::Left) => F::Card(i.saturating_sub(1)),
        (F::Card(i), Dir::Right) => F::Card((i + 1).min(last)),
        (F::Card(i), Dir::Up) => F::Close(i),
        (F::Card(_), Dir::Down) => F::Clear,
        (F::Close(i), Dir::Down) => F::Card(i),
        (F::Close(i), Dir::Left | Dir::Right) => moved(F::Card(i), d, live, mid),
        (F::Close(_), Dir::Up) => f,
        (F::Clear, Dir::Right) => F::Shot,
        (F::Shot, Dir::Left) => F::Clear,
        (F::Clear | F::Shot, Dir::Up) => F::Card(mid.min(last)),
        (F::Clear | F::Shot, _) => f,
    }
}

fn dir(text: &str) -> Option<Dir> {
    use slint::platform::Key;
    let is = |k: Key| text == slint::SharedString::from(k).as_str();
    Some(match () {
        _ if is(Key::LeftArrow) => Dir::Left,
        _ if is(Key::RightArrow) => Dir::Right,
        _ if is(Key::UpArrow) => Dir::Up,
        _ if is(Key::DownArrow) => Dir::Down,
        _ => return None,
    })
}

impl Stage {
    /// Live cards, in carousel order.
    fn live_ids(&self) -> Vec<crate::lifecycle::Key> {
        self.cards.iter().filter(|c| !c.gone).map(|c| c.id.clone()).collect()
    }
    /// The card nearest the middle of the carousel.
    fn middle(&self) -> usize {
        ((self.scroll.target / PITCH).round().max(0.0) as usize).min(self.live().saturating_sub(1))
    }
    /// Focus flags for the i-th card (all cards, gone ones included) and the row below.
    pub fn focus_flags(&self, i: usize) -> (bool, bool) {
        if !taunus_focus::keys_visible() || self.cards.get(i).is_none_or(|c| c.gone) {
            return (false, false);
        }
        let n = self.cards[..i].iter().filter(|c| !c.gone).count();
        (self.kfocus == F::Card(n), self.kfocus == F::Close(n))
    }
    pub fn focus_row(&self) -> i32 {
        match self.kfocus {
            _ if !taunus_focus::keys_visible() || self.live() == 0 => 0,
            F::Clear => 1,
            F::Shot => 2,
            _ => 0,
        }
    }
}

impl Shell {
    /// Recents opened: from an app the previous one (card 1), from home the first.
    pub fn recents_keys_begin(&mut self) {
        let i = if self.nav.under == State::App { 1 } else { 0 };
        let live = self.stage.live();
        self.stage.kfocus = if live == 0 { F::Clear } else { F::Card(i.min(live - 1)) };
        if taunus_focus::keys_visible() {
            self.recents_scroll();
        }
        self.stage_render();
    }

    fn recents_scroll(&mut self) {
        if let F::Card(i) | F::Close(i) = self.stage.kfocus {
            self.stage.scroll.to(i as f32 * PITCH, None, None);
            self.animate();
        }
    }

    pub fn recents_key(&mut self, ev: &KeyEv) {
        use slint::platform::Key;
        if self.stage.mode != Mode::Recents || ev.kind == KeyKind::Release {
            return;
        }
        let t = ev.text.as_str();
        let is = |k: Key| t == slint::SharedString::from(k).as_str();
        if is(Key::Escape) {
            if ev.kind == KeyKind::Press && self.fire(Ev::Close) {
                self.stage_close(None);
            }
            return;
        }
        let ok = is(Key::Return) || t == " ";
        let d = dir(t);
        if !ok && d.is_none() {
            return;
        }
        // the first key only shows where the focus is
        if !taunus_focus::keys_visible() {
            taunus_focus::note_key();
            if matches!(self.stage.kfocus, F::Card(_) | F::Close(_)) {
                // a swipe may have moved the carousel: the focus follows it
                self.stage.kfocus = F::Card(self.stage.middle());
            }
            self.stage_render();
            return;
        }
        let live = self.stage.live();
        if let Some(d) = d {
            self.stage.kfocus = moved(self.stage.kfocus, d, live, self.stage.middle());
            self.recents_scroll();
            self.stage_render();
            return;
        }
        if ev.kind != KeyKind::Press {
            return;
        }
        let ids = self.stage.live_ids();
        match self.stage.kfocus {
            F::Card(i) => {
                if let Some(h) = ids.get(i).cloned() {
                    if self.fire(Ev::Select) {
                        self.select_key(&h);
                        self.stage_close(Some(h));
                    }
                }
            }
            F::Close(i) => {
                let Some(h) = ids.get(i).cloned() else { return };
                let height = self.size.1;
                if let Some(c) = self.stage.cards.iter_mut().find(|c| c.id == h) {
                    c.gone = true;
                    c.y.to(-height, Some(0.28), None);
                }
                self.remove_key(&h);
                self.reflow();
                let live = self.stage.live();
                self.stage.kfocus = if live == 0 { F::Clear } else { F::Card(i.min(live - 1)) };
                self.recents_scroll();
                self.animate();
            }
            F::Clear if live > 0 => self.clear_recents(),
            F::Shot if live > 0 => self.screenshot(true),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves() {
        assert_eq!(moved(F::Card(0), Dir::Left, 3, 1), F::Card(0));
        assert_eq!(moved(F::Card(0), Dir::Right, 3, 1), F::Card(1));
        assert_eq!(moved(F::Card(2), Dir::Right, 3, 1), F::Card(2));
        assert_eq!(moved(F::Card(1), Dir::Up, 3, 1), F::Close(1));
        assert_eq!(moved(F::Close(1), Dir::Up, 3, 1), F::Close(1));
        assert_eq!(moved(F::Close(1), Dir::Down, 3, 1), F::Card(1));
        assert_eq!(moved(F::Close(1), Dir::Right, 3, 1), F::Card(2));
        assert_eq!(moved(F::Card(1), Dir::Down, 3, 1), F::Clear);
        assert_eq!(moved(F::Clear, Dir::Right, 3, 1), F::Shot);
        assert_eq!(moved(F::Shot, Dir::Left, 3, 1), F::Clear);
        assert_eq!(moved(F::Shot, Dir::Up, 3, 1), F::Card(1));
        assert_eq!(moved(F::Clear, Dir::Down, 3, 1), F::Clear);
        assert_eq!(moved(F::Clear, Dir::Up, 0, 1), F::Clear);
    }
}
