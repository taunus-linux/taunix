//! Keys before Slint sees them: showing the focus, leaving text fields, Tab, pages and Back.
use crate::keys::{classify, Class};
use crate::window::registered;
use crate::{nav, state, tree, Dir, KeyKind, Verdict};
use i_slint_core::item_tree::ItemRc;
use i_slint_core::items::{FocusReason, TextInput};
use i_slint_core::platform::WindowEvent;
use i_slint_core::window::WindowInner;

fn text_state(item: &ItemRc) -> Option<(usize, i32, i32, bool)> {
    let t = item.downcast::<TextInput>()?;
    let t = t.as_pin_ref();
    let f = || TextInput::FIELD_OFFSETS;
    Some((
        f().text().apply_pin(t).get().len(),
        f().cursor_position_byte_offset().apply_pin(t).get(),
        f().anchor_position_byte_offset().apply_pin(t).get(),
        f().single_line().apply_pin(t).get(),
    ))
}

/// Before Slint sees a key. Swallow: do not dispatch it.
pub fn pre_key(w: &slint::Window, text: &str, kind: KeyKind) -> Verdict {
    let c = classify(text);
    if c == Class::Modifier || kind == KeyKind::Release || !registered(w) {
        return Verdict::Pass;
    }
    let repeat = kind == KeyKind::Repeat;
    if !state::keys() {
        state::set_keys(true);
        if matches!(c, Class::Dir(_) | Class::Ok | Class::Tab { .. }) {
            return show_focus(w, c);
        }
    }
    if !repeat {
        nav::settle(w);
    }
    if repeat && matches!(c, Class::Ok | Class::Back) {
        return Verdict::Swallow;
    }
    let f = nav::focused(w);
    if let (Some(f), Class::Dir(d)) = (&f, c) {
        if leaves_text_field(f, d) {
            nav::step(w, d, repeat);
            return Verdict::Swallow;
        }
    }
    match c {
        Class::Printable => {
            // a selected TextField: start editing, the character lands in it
            if let Some(f) = f.filter(|f| !tree::text_input(f)) {
                start_editing(w, &f);
            }
            Verdict::Pass
        }
        Class::Back if crate::back::press(w) => Verdict::Swallow,
        Class::Tab { back } => {
            nav::tab(w, back);
            Verdict::Swallow
        }
        Class::Page { up } => {
            nav::page(w, up);
            Verdict::Swallow
        }
        _ => Verdict::Pass,
    }
}

/// The first navigation key after touch or mouse only shows the focus, at the stop last pressed.
fn show_focus(w: &slint::Window, c: Class) -> Verdict {
    let anchor = state::with(w, |s| std::mem::take(&mut s.anchor)).and_then(|a| a.upgrade());
    match anchor.filter(|a| tree::reachable(w, a)) {
        Some(a) if nav::focused(w).as_ref() != Some(&a) => nav::focus(w, &a, true),
        _ => nav::settle(w),
    }
    let editing = nav::focused(w).is_some_and(|f| tree::text_input(&f));
    if editing && matches!(c, Class::Dir(_)) {
        Verdict::Pass
    } else {
        Verdict::Swallow
    }
}

/// `f` is a text field and an arrow towards `d` has nothing left to move inside it.
fn leaves_text_field(f: &ItemRc, d: Dir) -> bool {
    let Some((len, cur, anchor, single)) = text_state(f).filter(|_| tree::text_input(f)) else {
        return false;
    };
    match d {
        Dir::Up | Dir::Down => single,
        Dir::Left => cur == 0 && anchor == 0,
        Dir::Right => cur as usize >= len && anchor == cur,
    }
}

/// Focus the text input inside `f` (if any), cursor at the end.
fn start_editing(w: &slint::Window, f: &ItemRc) {
    let Some(input) = find_input(f) else { return };
    let inner = WindowInner::from_pub(w);
    inner.set_focus_item(&input, true, FocusReason::Programmatic);
    if let Some(t) = input.downcast::<TextInput>() {
        t.as_pin_ref().set_selection_offsets(&inner.window_adapter(), &input, i32::MAX, i32::MAX);
    }
}

fn find_input(i: &ItemRc) -> Option<ItemRc> {
    tree::children(i).find_map(|c| {
        if tree::text_input(&c) && tree::reachable_cheap(&c) {
            Some(c)
        } else {
            find_input(&c)
        }
    })
}

/// Press and release `text` as a keyboard would (tests, forwarding).
pub fn send_key(w: &slint::Window, text: &str) {
    let text: slint::SharedString = text.into();
    if pre_key(w, &text, KeyKind::Press) == Verdict::Pass {
        w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    }
    if pre_key(w, &text, KeyKind::Release) == Verdict::Pass {
        w.dispatch_event(WindowEvent::KeyReleased { text });
    }
}
