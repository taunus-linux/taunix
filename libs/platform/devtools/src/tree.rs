//! The element tree of a window, written as Slint-like markup with the values on screen right now.
//!
//! ```text
//! // taunus-settings · main · 1280x800 px · scale 1
//! SettingsWindow {
//!     ListRow /* Rectangle */ { x: 44px; y: 138px; width: 1184px; height: 56px;
//!             background: #201c1fff;
//!         Text { x: 72px; y: 17px; width: 46px; height: 22px; text: "Wi-Fi";
//!             font-size: 17px; color: #f3f2f5ff; }
//!     }
//! }
//! ```
//! Positions are relative to the parent, like in a .slint file. Elements that the compiler merged
//! into one item (a layout and its first child, a component and its root) share one line; the
//! name is `Component` with the built-in element it is made of in a comment.
use crate::props::{props, px};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::{
    BasicBorderRectangle, BorderRectangle, ClippedImage, ComplexText, Flickable, ImageItem,
    Opacity, Rectangle, SimpleText, TextInput, TouchArea,
};
use i_slint_core::window::WindowInner;
use std::fmt::Write;

/// What kind of outline an element gets in the layout bounds overlay.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Touch,
    Other,
}

/// An element's rectangle in window coordinates (logical pixels).
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: Kind,
}

fn root(window: &slint::Window) -> ItemRc {
    ItemRc::new_root(WindowInner::from_pub(window).component())
}

fn children(item: &ItemRc) -> impl Iterator<Item = ItemRc> {
    std::iter::successors(item.first_child(), |c| c.next_sibling())
}

/// Markup for one window (see the module docs).
pub fn dump(window: &slint::Window, app: &str, name: &str) -> String {
    let s = window.size();
    let mut out = format!(
        "// {app} · {name} · {}x{} px · scale {}\n",
        s.width,
        s.height,
        window.scale_factor()
    );
    node(&root(window), 0, &mut out);
    out
}

/// Every visible element with a size, in window coordinates (for the bounds overlay).
pub fn bounds(window: &slint::Window) -> Vec<Bounds> {
    fn walk(item: &ItemRc, out: &mut Vec<Bounds>) {
        if !item.is_visible() || hidden(item) {
            return;
        }
        let g = item.geometry();
        if g.size.width >= 1.0 && g.size.height >= 1.0 {
            let p = item.map_to_window(g.origin); // (maps a point of the parent: add its own x/y)
            let kind =
                if item.downcast::<TouchArea>().is_some() { Kind::Touch } else { Kind::Other };
            out.push(Bounds { x: p.x, y: p.y, w: g.size.width, h: g.size.height, kind });
        }
        for c in children(item) {
            walk(&c, out);
        }
    }
    let mut out = Vec::new();
    walk(&root(window), &mut out);
    out
}

/// Faded out completely (an `opacity: 0` subtree): nothing of it is on screen.
fn hidden(item: &ItemRc) -> bool {
    item.downcast::<Opacity>()
        .is_some_and(|o| Opacity::FIELD_OFFSETS.opacity().apply_pin(o.as_pin_ref()).get() < 0.01)
}

/// `ListRow /* Rectangle */`, `pw := TextField /* TextInput */`, or the built-in name alone.
fn label(item: &ItemRc) -> String {
    let builtin = builtin(item);
    let mut names = Vec::new();
    let mut id = String::new();
    for e in 0..item.element_count().unwrap_or(0) {
        let Some(chain) = item.element_type_names_and_ids(e) else { continue };
        if let Some(layout) = item.element_layout_kind(e) {
            names.push(layout_name(&layout).to_string());
        }
        // outermost component first. Ids come as `Component::id`; a component's root element is
        // `Component::root`: then the component is the better name than the built-in it is made of
        if let Some((t, i)) = chain.first() {
            let (comp, local) = i.rsplit_once("::").unwrap_or(("", i.as_str()));
            let t = if local == "root" && !comp.is_empty() { comp } else { t.as_str() };
            if !t.is_empty() {
                names.push(t.to_string());
            }
            if id.is_empty() && !local.is_empty() && local != "root" {
                id = local.to_string();
            }
        }
    }
    names.dedup();
    let mut s = String::new();
    if !id.is_empty() {
        let _ = write!(s, "{id} := ");
    }
    match names.as_slice() {
        // an empty Rectangle: the compiler drops its item type
        [] if builtin.is_empty() => s += "Rectangle",
        [] => s += builtin,
        [one] if one == builtin => s += builtin,
        many => {
            s += &many.join(" > ");
            if !builtin.is_empty() && many.last().map(String::as_str) != Some(builtin) {
                let _ = write!(s, " /* {builtin} */");
            }
        }
    }
    s
}

fn layout_name(kind: &str) -> &str {
    match kind {
        "h-box" => "HorizontalLayout",
        "v-box" => "VerticalLayout",
        "grid" => "GridLayout",
        "flex-box" => "FlexboxLayout",
        other => other,
    }
}

fn builtin(item: &ItemRc) -> &'static str {
    macro_rules! is {
        ($($t:ty => $n:literal),*) => {
            $(if item.downcast::<$t>().is_some() { return $n; })*
        };
    }
    is!(
        SimpleText => "Text",
        ComplexText => "Text",
        TextInput => "TextInput",
        Rectangle => "Rectangle",
        BasicBorderRectangle => "Rectangle",
        BorderRectangle => "Rectangle",
        TouchArea => "TouchArea",
        ImageItem => "Image",
        ClippedImage => "Image",
        Opacity => "Opacity",
        Flickable => "Flickable"
    );
    ""
}

/// Items the compiler adds around `if`/`for` and the like: no name, no size, at the parent's
/// origin. They are left out and their children shown in their place (same coordinates).
fn is_scaffold(item: &ItemRc) -> bool {
    let g = item.geometry();
    let named = (0..item.element_count().unwrap_or(0)).any(|e| {
        item.element_type_names_and_ids(e).is_some_and(|c| c.iter().any(|(t, _)| !t.is_empty()))
    });
    !named
        && builtin(item).is_empty()
        && g.origin.x == 0.0
        && g.origin.y == 0.0
        && (g.size.width == 0.0 || g.size.height == 0.0)
}

fn visible_children(item: &ItemRc) -> Vec<ItemRc> {
    let mut v = Vec::new();
    for c in children(item).filter(|c| c.is_visible()) {
        if is_scaffold(&c) {
            v.extend(visible_children(&c));
        } else {
            v.push(c);
        }
    }
    v
}

fn node(item: &ItemRc, depth: usize, out: &mut String) {
    if !item.is_visible() {
        return;
    }
    let g = item.geometry();
    let pad = "    ".repeat(depth);
    let mut line = format!(
        "{pad}{} {{ x: {}; y: {}; width: {}; height: {};",
        label(item),
        px(g.origin.x),
        px(g.origin.y),
        px(g.size.width),
        px(g.size.height)
    );
    for (k, v) in props(item) {
        let _ = write!(line, " {k}: {v};");
    }
    let kids = visible_children(item);
    if kids.is_empty() {
        let _ = writeln!(out, "{line} }}");
        return;
    }
    let _ = writeln!(out, "{line}");
    for c in &kids {
        node(c, depth + 1, out);
    }
    let _ = writeln!(out, "{pad}}}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_names() {
        assert_eq!(layout_name("v-box"), "VerticalLayout");
        assert_eq!(layout_name("other"), "other");
    }
}
