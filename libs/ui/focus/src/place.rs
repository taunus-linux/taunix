//! Where an item was, kept relative to what surrounds it: when the item is gone, that says where
//! it would be now, also after a list was scrolled.
use crate::pick::Rect;
use crate::tree;
use i_slint_core::item_tree::{ItemRc, ItemWeak};

pub struct Place {
    rect: Rect,
    /// its ancestors, nearest first, and where it was within each
    anchors: Vec<(ItemWeak, f32, f32)>,
}

impl Place {
    pub fn of(item: &ItemRc) -> Place {
        let rect = tree::rect(item);
        let anchors = tree::ancestors(item)
            .skip(1)
            .map(|a| {
                let at = tree::rect(&a);
                (a.downgrade(), rect.x - at.x, rect.y - at.y)
            })
            .collect();
        Place { rect, anchors }
    }

    /// From the nearest ancestor still there; else where it last was.
    pub fn now(&self) -> Rect {
        self.anchors
            .iter()
            .find_map(|(a, x, y)| {
                let at = tree::rect(&a.upgrade()?);
                Some(Rect::new(at.x + x, at.y + y, self.rect.w, self.rect.h))
            })
            .unwrap_or(self.rect)
    }
}
