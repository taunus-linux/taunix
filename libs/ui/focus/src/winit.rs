//! Apps on winit: remote keys Slint does not know (Back, Select, OK) become Escape and Return,
//! every key passes `pre_key`, and touch and mouse presses reach `pointer` (Slint's event hook
//! never sees touch).
use crate::{pointer, pre_key, release, KeyKind, Verdict};
use slint::platform::{Key, WindowEvent};
use slint::winit_030::winit::event::{ElementState, KeyEvent, TouchPhase, WindowEvent as W};
use slint::winit_030::winit::keyboard::{Key as WKey, NamedKey};
use slint::winit_030::winit::platform::scancode::PhysicalKeyExtScancode;
use slint::winit_030::{EventResult, WinitWindowAccessor};

/// Remote keys that Slint would drop: what they mean. (evdev 158 KEY_BACK, 174 KEY_EXIT, 352
/// KEY_OK, 353 KEY_SELECT)
fn remote(e: &KeyEvent) -> Option<Key> {
    match &e.logical_key {
        WKey::Named(NamedKey::BrowserBack | NamedKey::GoBack | NamedKey::Exit) => Some(Key::Escape),
        WKey::Named(NamedKey::Select) => Some(Key::Return),
        WKey::Named(NamedKey::ContextMenu) => Some(Key::Menu),
        WKey::Unidentified(_) => match e.physical_key.to_scancode()? {
            158 | 174 => Some(Key::Escape),
            352 | 353 => Some(Key::Return),
            _ => None,
        },
        _ => None,
    }
}

/// The Slint key text of what navigation cares about ("" for the rest).
fn text(e: &KeyEvent, shift: bool) -> slint::SharedString {
    let k = match &e.logical_key {
        WKey::Named(NamedKey::ArrowUp) => Key::UpArrow,
        WKey::Named(NamedKey::ArrowDown) => Key::DownArrow,
        WKey::Named(NamedKey::ArrowLeft) => Key::LeftArrow,
        WKey::Named(NamedKey::ArrowRight) => Key::RightArrow,
        WKey::Named(NamedKey::Enter) => Key::Return,
        WKey::Named(NamedKey::Escape) => Key::Escape,
        WKey::Named(NamedKey::Tab) if shift => Key::Backtab,
        WKey::Named(NamedKey::Tab) => Key::Tab,
        WKey::Named(NamedKey::PageUp) => Key::PageUp,
        WKey::Named(NamedKey::PageDown) => Key::PageDown,
        WKey::Named(NamedKey::Space) => return " ".into(),
        WKey::Character(s) => return s.as_str().into(),
        _ => return "".into(),
    };
    k.into()
}

fn logical(
    w: &slint::Window,
    p: slint::winit_030::winit::dpi::PhysicalPosition<f64>,
) -> slint::LogicalPosition {
    let p = p.to_logical::<f32>(w.scale_factor() as f64);
    slint::LogicalPosition::new(p.x, p.y)
}

/// Hook the window's winit events (replaces an earlier winit event handler).
pub fn install(w: &slint::Window) {
    let mut cursor = slint::LogicalPosition::default();
    let mut shift = false;
    w.on_winit_window_event(move |w, ev| {
        match ev {
            W::Touch(t) if t.phase == TouchPhase::Started => pointer(w, logical(w, t.location)),
            W::Touch(t) if matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled) => {
                release(w)
            }
            W::CursorMoved { position, .. } => cursor = logical(w, *position),
            W::MouseInput { state: ElementState::Pressed, .. } => pointer(w, cursor),
            W::MouseInput { state: ElementState::Released, .. } => release(w),
            W::ModifiersChanged(m) => shift = m.state().shift_key(),
            W::KeyboardInput { event, .. } => {
                let kind = match (event.state, event.repeat) {
                    (ElementState::Released, _) => KeyKind::Release,
                    (_, true) => KeyKind::Repeat,
                    _ => KeyKind::Press,
                };
                if matches!(event.logical_key, WKey::Named(NamedKey::BrowserHome)) {
                    return EventResult::PreventDefault; // labwc binds Home
                }
                if let Some(k) = remote(event) {
                    let text: slint::SharedString = k.into();
                    if pre_key(w, &text, kind) == Verdict::Pass {
                        w.dispatch_event(match kind {
                            KeyKind::Press => WindowEvent::KeyPressed { text },
                            KeyKind::Repeat => WindowEvent::KeyPressRepeated { text },
                            KeyKind::Release => WindowEvent::KeyReleased { text },
                        });
                    }
                    return EventResult::PreventDefault;
                }
                if pre_key(w, &text(event, shift), kind) == Verdict::Swallow {
                    return EventResult::PreventDefault;
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}
