//! The cards as the rectangles stage.slint draws.
use super::{CardS, Mode};
use crate::{clamp01, Card, Shell};
use slint::Model;
use taunus_core::motion::lerp;

impl Shell {
    pub fn stage_render(&mut self) {
        let st = &self.stage;
        if st.mode == Mode::Idle {
            return;
        }
        let size = self.size;
        let (fade, rec) = (clamp01(st.fade.value), clamp01(st.rec.value));
        // While the app's card is pulled (and while it settles back or into Recents) the app itself
        // must not show through: the card is solid from the first pixel of the pull and the area
        // around it is the wallpaper. Only with a snapshot to show (else the real app stays until
        // Recents).
        let cover = match st.cards.first() {
            Some(c) if st.mode == Mode::Drag && self.key_thumb(&c.id).is_some() => {
                clamp01(c.m.value / 0.06)
            }
            _ => 0.0,
        };
        let scroll = st.scroll.value;
        let first = st.cards.first().map(|c| c.id.clone());
        let mut order: Vec<&CardS> = st.cards.iter().collect();
        // nearest the middle drawn last (on top), the selected card above all
        order.sort_by(|a, b| {
            let ka = -(a.x.value - scroll).abs()
                + if Some(&a.id) == st.selected.as_ref() { 1e6 } else { 0.0 };
            let kb = -(b.x.value - scroll).abs()
                + if Some(&b.id) == st.selected.as_ref() { 1e6 } else { 0.0 };
            ka.total_cmp(&kb)
        });
        let mut out = Vec::with_capacity(order.len());
        for c in order {
            let (x, y, w, h) = st.rect(c, size);
            let m = clamp01(c.m.value);
            let mut a =
                clamp01(m * 3.0).max(if Some(&c.id) == first.as_ref() { cover } else { 0.0 })
                    * fade;
            if Some(&c.id) != first.as_ref() && Some(&c.id) != st.selected.as_ref() {
                a *= rec;
            }
            a *= clamp01(1.0 + c.y.value / (size.1 * 0.45));
            let thumb = self.key_thumb(&c.id);
            let (focus, close_focus) = st
                .cards
                .iter()
                .position(|x| x.id == c.id)
                .map_or((false, false), |i| st.focus_flags(i));
            out.push(Card {
                x,
                y,
                w,
                h,
                radius: 30.0 * clamp01(m * 1.5),
                alpha: a,
                has_thumb: thumb.is_some(),
                thumb: thumb.unwrap_or_default(),
                icon: c.icon.clone(),
                icon_size: lerp(72.0, 112.0, m),
                name: c.name.clone().into(),
                tint: c.tint,
                head_alpha: if m > 0.55 { a * clamp01((m - 0.55) / 0.35) } else { 0.0 },
                focus,
                close_focus,
            });
        }
        let model = &st.model;
        if model.row_count() == out.len() {
            for (i, c) in out.into_iter().enumerate() {
                model.set_row_data(i, c);
            }
        } else {
            model.set_vec(out);
        }
        let ui = &self.w.stage;
        ui.set_dim(clamp01(st.dim.value).max(cover) * fade);
        ui.set_rec(rec);
        ui.set_recents(st.mode == Mode::Recents);
        ui.set_empty(st.live() == 0);
        ui.set_focus_row(st.focus_row());
    }
}
