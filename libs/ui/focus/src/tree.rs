//! The window's element tree as navigation sees it: focus stops, modal traps and marker elements, in reading
//! order, with what is reachable (on screen, or only scrolled out of a Flickable).
use crate::pick::Rect;
use i_slint_core::accessibility::AccessibleStringProperty;
use i_slint_core::item_tree::{ItemRc, ParentItemTraversalMode};
use i_slint_core::items::{Clip, Flickable, FocusScope, Opacity, TextInput};
use i_slint_core::window::WindowInner;

/// Element ids the engine looks for (`focus-trap := Rectangle { … }`; `_` and `-` count alike), and the theme's
/// FocusTrap / FocusPane components (for a component root, which has no id).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Marks {
    /// a modal scope: only stops inside the topmost one count
    pub trap: bool,
    /// default focus: the element, or its first stop
    pub default: bool,
    /// Back inside it returns focus to where it came from outside
    pub pane: bool,
    /// entered as a whole: its selected or last used stop (every pane is one)
    pub group: bool,
    /// the rectangle to scroll into view when its stop has focus
    pub reveal: bool,
}

pub fn marks(item: &ItemRc) -> Marks {
    let mut m = Marks::default();
    for e in 0..item.element_count().unwrap_or(0) {
        for (ty, id) in item.element_type_names_and_ids(e).unwrap_or_default() {
            match ty.as_str() {
                "FocusTrap" => m.trap = true,
                "FocusPane" => m.pane = true,
                "FocusGroup" => m.group = true,
                _ => {}
            }
            let local = id.rsplit("::").next().unwrap_or("").replace('_', "-");
            match local.as_str() {
                "focus-trap" => m.trap = true,
                "focus-default" => m.default = true,
                "focus-pane" => m.pane = true,
                "focus-group" => m.group = true,
                "focus-reveal" => m.reveal = true,
                _ => {}
            }
        }
    }
    m
}

pub fn root(w: &slint::Window) -> ItemRc {
    ItemRc::new_root(WindowInner::from_pub(w).component())
}

pub fn children(item: &ItemRc) -> impl Iterator<Item = ItemRc> {
    std::iter::successors(item.first_child(), |c| c.next_sibling())
}

pub fn parent(item: &ItemRc) -> Option<ItemRc> {
    item.parent_item(ParentItemTraversalMode::StopAtPopups)
}

/// The outermost group or pane around `item` that is not around `from`.
pub fn entered_group(item: &ItemRc, from: &ItemRc) -> Option<ItemRc> {
    let mut found = None;
    let mut cur = parent(item);
    while let Some(c) = cur {
        let m = marks(&c);
        if (m.group || m.pane) && !within(from, &c) {
            found = Some(c.clone());
        }
        cur = parent(&c);
    }
    found
}

/// `item` itself or one of its ancestors is `anc`.
pub fn within(item: &ItemRc, anc: &ItemRc) -> bool {
    let mut cur = Some(item.clone());
    while let Some(c) = cur {
        if c == *anc {
            return true;
        }
        cur = parent(&c);
    }
    false
}

/// The element's rectangle in window coordinates.
pub fn rect(item: &ItemRc) -> Rect {
    let g = item.geometry();
    let p = item.map_to_window(g.origin); // a point of the parent: this adds the item's own x/y
    Rect::new(p.x, p.y, g.size.width, g.size.height)
}

/// A FocusScope or TextInput that takes keyboard focus.
pub fn focusable(item: &ItemRc) -> bool {
    if let Some(f) = item.downcast::<FocusScope>() {
        let f = f.as_pin_ref();
        return FocusScope::FIELD_OFFSETS.enabled().apply_pin(f).get()
            && FocusScope::FIELD_OFFSETS.focus_on_tab_navigation().apply_pin(f).get();
    }
    text_input(item)
}

/// An editable TextInput.
pub fn text_input(item: &ItemRc) -> bool {
    item.downcast::<TextInput>().is_some_and(|t| {
        let t = t.as_pin_ref();
        TextInput::FIELD_OFFSETS.enabled().apply_pin(t).get()
            && !TextInput::FIELD_OFFSETS.read_only().apply_pin(t).get()
    })
}

fn gone(item: &ItemRc) -> bool {
    item.downcast::<Opacity>()
        .is_some_and(|o| Opacity::FIELD_OFFSETS.opacity().apply_pin(o.as_pin_ref()).get() < 0.01)
        || item.downcast::<Clip>().is_some_and(|c| {
            let c = c.as_pin_ref();
            Clip::FIELD_OFFSETS.is_visibility_clip().apply_pin(c).get()
                && Clip::FIELD_OFFSETS.clip().apply_pin(c).get()
        })
}

fn clips(item: &ItemRc) -> bool {
    item.borrow().as_ref().clips_children()
}

pub fn is_flickable(item: &ItemRc) -> bool {
    item.downcast::<Flickable>().is_some()
}

pub fn selected(item: &ItemRc) -> bool {
    item.accessible_string_property(AccessibleStringProperty::ItemSelected)
        .is_some_and(|s| s == "true")
}

pub fn label(item: &ItemRc) -> Option<String> {
    item.accessible_string_property(AccessibleStringProperty::Label)
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
}

/// A focus stop: a focusable element that is not inside another stop.
pub struct Stop {
    pub item: ItemRc,
    pub rect: Rect,
}

/// One walk over the reachable tree.
#[derive(Default)]
pub struct Scan {
    /// in reading order
    pub stops: Vec<Stop>,
    /// reachable traps in reading order: the last one is the topmost
    pub traps: Vec<ItemRc>,
    /// reachable `focus-default` elements
    pub defaults: Vec<ItemRc>,
}

impl Scan {
    pub fn of(w: &slint::Window) -> Scan {
        let mut s = Scan::default();
        let size = w.size().to_logical(w.scale_factor());
        walk(&root(w), Some(Rect::new(0.0, 0.0, size.width, size.height)), false, &mut s);
        s
    }

    pub fn trap(&self) -> Option<&ItemRc> {
        self.traps.last()
    }

    /// Indexes of the stops inside the topmost trap.
    pub fn scope(&self) -> Vec<usize> {
        let t = self.trap();
        (0..self.stops.len())
            .filter(|&i| t.is_none_or(|t| within(&self.stops[i].item, t)))
            .collect()
    }

    /// The stop that is `item` or contains it.
    pub fn stop_of(&self, item: &ItemRc) -> Option<usize> {
        let mut cur = Some(item.clone());
        while let Some(c) = cur {
            if let Some(i) = self.stops.iter().position(|s| s.item == c) {
                return Some(i);
            }
            cur = parent(&c);
        }
        None
    }
}

/// `clip`: the area children of non-Flickable clipping ancestors must overlap (None inside a Flickable, which
/// can scroll them into view). `in_stop`: an ancestor is already a stop.
fn walk(item: &ItemRc, clip: Option<Rect>, in_stop: bool, s: &mut Scan) {
    if gone(item) {
        return;
    }
    let r = rect(item);
    let inside = clip.is_none_or(|c| c.overlaps(&r));
    let m = marks(item);
    let mut child_in_stop = in_stop;
    if inside && r.w > 0.0 && r.h > 0.0 {
        if m.trap {
            s.traps.push(item.clone());
        }
        if m.default {
            s.defaults.push(item.clone());
        }
        if !in_stop && focusable(item) {
            s.stops.push(Stop { item: item.clone(), rect: r });
            child_in_stop = true;
        }
    }
    let child_clip = if is_flickable(item) {
        if !inside {
            return;
        }
        None
    } else if clips(item) {
        if !inside {
            return;
        }
        Some(clip.map_or(r, |c| c.intersect(&r)))
    } else {
        clip
    };
    for c in children(item) {
        walk(&c, child_clip, child_in_stop, s);
    }
}

/// `item` is shown as far as its own ancestors tell (no window clip test).
pub fn reachable_cheap(item: &ItemRc) -> bool {
    let mut cur = Some(item.clone());
    while let Some(c) = cur {
        if gone(&c) {
            return false;
        }
        cur = parent(&c);
    }
    let g = item.geometry();
    g.size.width > 0.0 && g.size.height > 0.0
}

/// `item` is still in the tree, shown, and not clipped away (scrolled out of a Flickable is fine).
pub fn reachable(w: &slint::Window, item: &ItemRc) -> bool {
    let size = w.size().to_logical(w.scale_factor());
    let mut chain = vec![item.clone()];
    let mut cur = parent(item);
    while let Some(c) = cur {
        cur = parent(&c);
        chain.push(c);
    }
    if chain.last().is_none_or(|r| *r != root(w)) {
        return false; // detached (an `if` removed it) or in a popup
    }
    let mut clip = Some(Rect::new(0.0, 0.0, size.width, size.height));
    for (i, a) in chain.iter().rev().enumerate() {
        if gone(a) {
            return false;
        }
        let r = rect(a);
        let inside = clip.is_none_or(|c| c.overlaps(&r));
        // as in `walk`: only what clips (and the item itself) has to be inside
        if i + 1 == chain.len() {
            return inside && r.w > 0.0 && r.h > 0.0;
        }
        if is_flickable(a) {
            if !inside {
                return false;
            }
            clip = None;
        } else if clips(a) {
            if !inside {
                return false;
            }
            clip = Some(clip.map_or(r, |c| c.intersect(&r)));
        }
    }
    true
}
