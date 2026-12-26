//! The swipe-up gesture and Recents. The pill (bottom edge) takes the finger; the stage (one
//! full-screen surface, mapped only while something is on it) draws the app shrinking into its
//! card under the finger and the carousel it turns into. Geometry comes from springs stepped in
//! `Shell::frame`, the cards are handed to Slint as plain rectangles.

use crate::lifecycle::Key;
use crate::{clamp01, with, Card, Shell};
use slint::{ComponentHandle, VecModel};
use std::rc::Rc;
use std::time::Instant;
use taunus_core::motion::{lerp, Spring, Tracker};

pub const CARD_W: f32 = 640.0;
pub const CARD_H: f32 = 400.0;
pub const CARD_GAP: f32 = 36.0;
pub const PITCH: f32 = CARD_W + CARD_GAP;

mod carousel;
mod pill;
mod recents_keys;
mod render;
mod touch;
pub use pill::Pill;
pub use recents_keys::RecentsFocus;
pub const MORPH_PX: f32 = 420.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Idle,
    Drag,
    Recents,
    Closing,
}

pub struct CardS {
    pub id: Key,
    icon: slint::Image,
    tint: bool,
    name: String,
    m: Spring,
    x: Spring,
    y: Spring,
    gone: bool,
}

pub struct Stage {
    pub mode: Mode,
    dim: Spring,
    rec: Spring,
    fade: Spring,
    scroll: Spring,
    pub cards: Vec<CardS>,
    selected: Option<Key>,
    hit: Option<Key>,
    scroll0: f32,
    trk: Tracker,
    cancelled: bool,
    last: (f32, f32),
    /// reset once everything settled (drag released, recents closing)
    reset_when_settled: bool,
    /// after Recents was left by pulling the bar down again: the card follows the finger softly
    /// until then
    blend_until: Option<Instant>,
    model: Rc<VecModel<Card>>,
    /// keys: what has the focus in Recents (recents_keys.rs)
    kfocus: RecentsFocus,
}

impl Stage {
    pub fn new() -> Stage {
        Stage {
            mode: Mode::Idle,
            dim: Spring::new(0.0, 0.3, 1.0, 0.002),
            rec: Spring::new(0.0, 0.3, 1.0, 0.002),
            fade: Spring::new(1.0, 0.25, 1.0, 0.002),
            scroll: Spring::new(0.0, 0.35, 1.0, 0.5),
            cards: Vec::new(),
            selected: None,
            hit: None,
            scroll0: 0.0,
            trk: Tracker::default(),
            cancelled: false,
            last: (0.0, 0.0),
            reset_when_settled: false,
            blend_until: None,
            model: Rc::new(VecModel::default()),
            kfocus: RecentsFocus::default(),
        }
    }

    fn springs(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.dim, &mut self.rec, &mut self.fade, &mut self.scroll]
            .into_iter()
            .chain(self.cards.iter_mut().flat_map(|c| [&mut c.m, &mut c.x, &mut c.y]))
    }

    fn live(&self) -> usize {
        self.cards.iter().filter(|c| !c.gone).count()
    }

    fn rect(&self, c: &CardS, (w, h): (f32, f32)) -> (f32, f32, f32, f32) {
        let m = c.m.value;
        let (cw, ch) = (lerp(w, CARD_W, m), lerp(h, CARD_H, m));
        let cx = w / 2.0 + c.x.value - self.scroll.value;
        let cy = h / 2.0 - 22.0 * clamp01(m) + c.y.value;
        (cx - cw / 2.0, cy - ch / 2.0, cw, ch)
    }

    fn clear_rect((w, h): (f32, f32)) -> (f32, f32, f32, f32) {
        (w / 2.0 - 100.0, h / 2.0 + CARD_H / 2.0 + 60.0, 200.0, 54.0)
    }

    /// The screenshot button, right of "Clear all".
    fn shot_rect((w, h): (f32, f32)) -> (f32, f32, f32, f32) {
        (w / 2.0 + 100.0 + 16.0, h / 2.0 + CARD_H / 2.0 + 60.0, 54.0, 54.0)
    }

    fn card_at(&self, x: f32, y: f32, size: (f32, f32)) -> Option<Key> {
        let mut v: Vec<&CardS> = self.cards.iter().filter(|c| !c.gone).collect();
        v.sort_by(|a, b| {
            (a.x.value - self.scroll.value).abs().total_cmp(&(b.x.value - self.scroll.value).abs())
        });
        v.into_iter()
            .find(|c| {
                let (cx, cy, w, h) = self.rect(c, size);
                cx <= x && x <= cx + w && cy <= y && y <= cy + h
            })
            .map(|c| c.id.clone())
    }
}

impl Shell {
    pub fn setup_stage(&mut self) {
        self.w.stage.set_cards(self.stage.model.clone().into());
        self.w.stage.set_swipe_hint(!taunus_core::settings::Settings::load().bool(touch::SWIPED));
        if let Some(l) = crate::layer_of(self.w.stage.window()) {
            l.set_touch_handler(|t| {
                with(|sh| sh.stage_touch(t));
            });
        }
        if let Some(l) = crate::layer_of(self.w.pill.window()) {
            l.set_touch_handler(|t| {
                with(|sh| sh.pill_touch(t));
            });
        }
    }
}
