//! The values of an element as they are on screen, formatted as .slint literals.
use i_slint_core::graphics::{Brush, Color, Image};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::{
    BasicBorderRectangle, BorderRectangle, ClippedImage, ComplexText, ImageItem, Opacity,
    Rectangle, SimpleText, TextInput, TouchArea,
};

/// `12px`, `14.4px`: at most two decimals.
pub fn px(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    format!("{r}px")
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
pub fn props(item: &ItemRc) -> Vec<(&'static str, String)> {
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
        border_props(
            &mut p,
            get!(r, BasicBorderRectangle, background),
            get!(r, BasicBorderRectangle, border_radius).get(),
            get!(r, BasicBorderRectangle, border_width).get(),
            || get!(r, BasicBorderRectangle, border_color),
        );
    } else if let Some(r) = item.downcast::<BorderRectangle>() {
        let r = r.as_pin_ref();
        border_props(
            &mut p,
            get!(r, BorderRectangle, background),
            get!(r, BorderRectangle, border_radius).get(),
            get!(r, BorderRectangle, border_width).get(),
            || get!(r, BorderRectangle, border_color),
        );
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

/// Background, then radius and border only where there is one.
fn border_props(
    p: &mut Vec<(&'static str, String)>,
    background: Brush,
    radius: f32,
    width: f32,
    border_color: impl FnOnce() -> Brush,
) {
    p.push(("background", brush(&background)));
    if radius > 0.0 {
        p.push(("border-radius", px(radius)));
    }
    if width > 0.0 {
        p.push(("border-width", px(width)));
        p.push(("border-color", brush(&border_color())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_quotes() {
        assert_eq!(color(Color::from_argb_u8(0x80, 0x12, 0x34, 0x56)), "#12345680");
        assert_eq!(quote("a \"b\"\nc"), r#""a \"b\"\nc""#);
        assert_eq!(
            (px(14.400001), px(56.0), px(2.25)),
            ("14.4px".into(), "56px".into(), "2.25px".into())
        );
    }
}
