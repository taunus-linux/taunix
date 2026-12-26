//! The element tree of a window, written as Slint-like markup with the values on screen right now.
//!
//! ```text
//! // taunus-settings · main · 1280x800 px · scale 1
//! SettingsWindow {
//!     ListRow /* Rectangle */ { x: 44px; y: 138px; width: 1184px; height: 56px; background: #201c1fff;
//!         Text { x: 72px; y: 17px; width: 46px; height: 22px; text: "Wi-Fi"; font-size: 17px; color: #f3f2f5ff; }
//!     }
//! }
//! ```
//! Positions are relative to the parent, like in a .slint file. Elements that the compiler merged
//! into one item (a layout and its first child, a component and its root) share one line; the
//! name is `Component` with the built-in element it is made of in a comment.
use i_slint_core::graphics::{Brush, Color, Image};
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
        [] if builtin.is_empty() => s += "Rectangle", // an empty Rectangle: the compiler drops its item type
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

/// `12px`, `14.4px`: at most two decimals.
fn px(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    format!("{r}px")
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
    is!(SimpleText => "Text", ComplexText => "Text", TextInput => "TextInput", Rectangle => "Rectangle",
        BasicBorderRectangle => "Rectangle", BorderRectangle => "Rectangle", TouchArea => "TouchArea",
        ImageItem => "Image", ClippedImage => "Image", Opacity => "Opacity", Flickable => "Flickable");
    ""
}

fn color(c: Color) -> String {
    let [a, r, g, b] = [c.alpha(), c.red(), c.green(), c.blue()];
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn brush(b: &Brush) -> String {
    match b {
        Brush::SolidColor(c) => color(*c),
        Brush::LinearGradient(_) => "@linear-gradient(…)".into(),
        Brush::RadialGradient(_) => "@radial-gradient(…)".into(),
        _ => "…".into(),
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

fn image(i: &Image) -> String {
    match i.path() {
        Some(p) => format!("@image-url({})", quote(&p.display().to_string())),
        None => {
            let s = i.size();
            if s.width == 0 {
                "none".into()
            } else {
                format!("/* image {}x{} */", s.width, s.height)
            }
        }
    }
}

/// The values worth reading for this item's built-in element.
fn props(item: &ItemRc) -> Vec<(&'static str, String)> {
    let mut p = Vec::new();
    macro_rules! get {
        ($pin:expr, $t:ty, $f:ident) => {
            <$t>::FIELD_OFFSETS.$f().apply_pin($pin).get()
        };
    }
    if let Some(t) = item.downcast::<SimpleText>() {
        let t = t.as_pin_ref();
        p.push(("text", quote(&get!(t, SimpleText, text))));
        p.push(("font-size", px(get!(t, SimpleText, font_size).get())));
        p.push(("color", brush(&get!(t, SimpleText, color))));
    } else if let Some(t) = item.downcast::<ComplexText>() {
        let t = t.as_pin_ref();
        p.push(("text", quote(&get!(t, ComplexText, text))));
        p.push(("font-size", px(get!(t, ComplexText, font_size).get())));
        p.push(("color", brush(&get!(t, ComplexText, color))));
    } else if let Some(t) = item.downcast::<TextInput>() {
        let t = t.as_pin_ref();
        // password fields: only how long the text is
        if get!(t, TextInput, input_type) == i_slint_core::items::InputType::Password {
            let n = get!(t, TextInput, text).chars().count();
            p.push(("text", quote(&"•".repeat(n))));
        } else {
            p.push(("text", quote(&get!(t, TextInput, text))));
        }
        p.push(("font-size", px(get!(t, TextInput, font_size).get())));
    } else if let Some(r) = item.downcast::<Rectangle>() {
        p.push(("background", brush(&get!(r.as_pin_ref(), Rectangle, background))));
    } else if let Some(r) = item.downcast::<BasicBorderRectangle>() {
        let r = r.as_pin_ref();
        p.push(("background", brush(&get!(r, BasicBorderRectangle, background))));
        let radius = get!(r, BasicBorderRectangle, border_radius).get();
        if radius > 0.0 {
            p.push(("border-radius", px(radius)));
        }
        let bw = get!(r, BasicBorderRectangle, border_width).get();
        if bw > 0.0 {
            p.push(("border-width", px(bw)));
            p.push(("border-color", brush(&get!(r, BasicBorderRectangle, border_color))));
        }
    } else if let Some(r) = item.downcast::<BorderRectangle>() {
        let r = r.as_pin_ref();
        p.push(("background", brush(&get!(r, BorderRectangle, background))));
        let radius = get!(r, BorderRectangle, border_radius).get();
        if radius > 0.0 {
            p.push(("border-radius", px(radius)));
        }
        let bw = get!(r, BorderRectangle, border_width).get();
        if bw > 0.0 {
            p.push(("border-width", px(bw)));
            p.push(("border-color", brush(&get!(r, BorderRectangle, border_color))));
        }
    } else if let Some(i) = item.downcast::<ImageItem>() {
        p.push(("source", image(&get!(i.as_pin_ref(), ImageItem, source))));
    } else if let Some(i) = item.downcast::<ClippedImage>() {
        p.push(("source", image(&get!(i.as_pin_ref(), ClippedImage, source))));
    } else if let Some(t) = item.downcast::<TouchArea>() {
        if !get!(t.as_pin_ref(), TouchArea, enabled) {
            p.push(("enabled", "false".into()));
        }
    } else if let Some(o) = item.downcast::<Opacity>() {
        p.push(("opacity", format!("{:.2}", get!(o.as_pin_ref(), Opacity, opacity))));
    }
    p
}

/// Items the compiler adds around `if`/`for` and the like: no name, no size, at the parent's origin.
/// They are left out and their children shown in their place (same coordinates).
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
    fn colours_and_quotes() {
        assert_eq!(color(Color::from_argb_u8(0x80, 0x12, 0x34, 0x56)), "#12345680");
        assert_eq!(quote("a \"b\"\nc"), r#""a \"b\"\nc""#);
        assert_eq!(layout_name("v-box"), "VerticalLayout");
        assert_eq!(
            (px(14.400001), px(56.0), px(2.25)),
            ("14.4px".into(), "56px".into(), "2.25px".into())
        );
    }
}
