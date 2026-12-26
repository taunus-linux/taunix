//! wl_keyboard without xkbcommon: the shell has no free text entry, so the keys it needs
//! (navigation, OK, Back, digits) come straight from their evdev codes. Keys go to the surface with
//! keyboard focus: its own key handler first ([`Layer::set_key_handler`]), then the process-wide
//! filter ([`set_key_filter`]), then Slint.
use crate::state::State;
use crate::window::Layer;
use slint::platform::{Key, WindowEvent};
use slint::{LogicalPosition, SharedString};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;
use wayland_client::protocol::wl_keyboard::{self, KeyState, WlKeyboard};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyKind {
    Press,
    Repeat,
    Release,
}

/// One key as Slint names it (`Key::UpArrow.into()`, "5", …).
#[derive(Clone, PartialEq, Debug)]
pub struct KeyEv {
    pub text: SharedString,
    pub kind: KeyKind,
}

type Filter = Box<dyn FnMut(&slint::Window, &KeyEv) -> bool>;
type PointerHook = Box<dyn FnMut(&slint::Window, LogicalPosition)>;

thread_local! {
    static FILTER: RefCell<Option<Filter>> = RefCell::new(None);
    static POINTER: RefCell<Option<PointerHook>> = RefCell::new(None);
    static REPEAT: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    /// evdev code of the key repeating
    static REPEAT_KEY: Cell<u32> = const { Cell::new(0) };
}

const SHIFT: [u32; 2] = [42, 54];

/// evdev code → Slint key text. Letters are not mapped (no text fields in the shell).
pub fn text(code: u32, shift: bool) -> Option<SharedString> {
    let k = match code {
        103 => Key::UpArrow,
        108 => Key::DownArrow,
        105 => Key::LeftArrow,
        106 => Key::RightArrow,
        28 | 96 | 352 | 353 => Key::Return,
        1 | 158 | 174 => Key::Escape,
        14 => Key::Backspace,
        15 if shift => Key::Backtab,
        15 => Key::Tab,
        102 => Key::Home,
        107 => Key::End,
        104 => Key::PageUp,
        109 => Key::PageDown,
        111 => Key::Delete,
        139 | 127 => Key::Menu,
        42 | 54 => Key::Shift,
        29 | 97 => Key::Control,
        56 => Key::Alt,
        57 => return Some(" ".into()),
        2..=10 => return Some(char::from(b'1' + (code - 2) as u8).to_string().into()),
        11 => return Some("0".into()),
        // keypad 7 8 9 / 4 5 6 / 1 2 3 / 0
        71..=73 => return Some(char::from(b'7' + (code - 71) as u8).to_string().into()),
        75..=77 => return Some(char::from(b'4' + (code - 75) as u8).to_string().into()),
        79..=81 => return Some(char::from(b'1' + (code - 79) as u8).to_string().into()),
        82 => return Some("0".into()),
        _ => return None,
    };
    Some(k.into())
}

/// Keys that repeat while held.
fn repeats(code: u32) -> bool {
    matches!(code, 103 | 108 | 105 | 106 | 14 | 2..=11 | 71..=82 | 104 | 109)
}

/// Sees every key before Slint (after the surface's own handler); `true` swallows it.
pub fn set_key_filter(f: impl FnMut(&slint::Window, &KeyEv) -> bool + 'static) {
    FILTER.with(|c| *c.borrow_mut() = Some(Box::new(f)));
}

/// Told of every touch-down and button press, before Slint sees it.
pub fn set_pointer_hook(f: impl FnMut(&slint::Window, LogicalPosition) + 'static) {
    POINTER.with(|c| *c.borrow_mut() = Some(Box::new(f)));
}

/// Run a boxed hook with no borrow held, so it may re-enter (a hook that dispatches to another
/// window).
fn call<T: ?Sized, R>(
    cell: &'static std::thread::LocalKey<RefCell<Option<Box<T>>>>,
    f: impl FnOnce(&mut Box<T>) -> R,
) -> Option<R> {
    let mut b = cell.with(|c| c.borrow_mut().take())?;
    let r = f(&mut b);
    cell.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            *c = Some(b);
        }
    });
    Some(r)
}

pub(crate) fn pointer_down(w: &slint::Window, p: LogicalPosition) {
    call(&POINTER, |h| h(w, p));
}

/// A key into a window as if it had keyboard focus: the filter, then Slint (for forwarding between
/// surfaces).
pub fn dispatch_key(w: &slint::Window, ev: &KeyEv) {
    if call(&FILTER, |f| f(w, ev)) == Some(true) {
        return;
    }
    let text = ev.text.clone();
    w.dispatch_event(match ev.kind {
        KeyKind::Press => WindowEvent::KeyPressed { text },
        KeyKind::Repeat => WindowEvent::KeyPressRepeated { text },
        KeyKind::Release => WindowEvent::KeyReleased { text },
    });
}

fn deliver(l: &Rc<Layer>, ev: &KeyEv) {
    if l.handle_key(ev) {
        return;
    }
    dispatch_key(&l.window, ev);
}

fn stop_repeat() {
    REPEAT_KEY.with(|k| k.set(0));
    REPEAT.with(|r| r.borrow_mut().take());
}

fn start_repeat(l: &Rc<Layer>, code: u32, ev: KeyEv, (rate, delay): (i32, i32)) {
    stop_repeat();
    if rate <= 0 {
        return;
    }
    REPEAT_KEY.with(|k| k.set(code));
    let weak: Weak<Layer> = Rc::downgrade(l);
    let every = Duration::from_millis((1000 / rate).max(10) as u64);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::SingleShot, Duration::from_millis(delay.max(0) as u64), move || {
        let weak = weak.clone();
        let ev = KeyEv { kind: KeyKind::Repeat, ..ev.clone() };
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, every, move || match weak.upgrade() {
            Some(l) if REPEAT_KEY.with(|k| k.get()) == code => deliver(&l, &ev),
            _ => stop_repeat(),
        });
        REPEAT.with(|r| *r.borrow_mut() = Some(t));
    });
    REPEAT.with(|r| *r.borrow_mut() = Some(t));
}

/// Keyboard state of the seat.
pub(crate) struct Kbd {
    pub kb: Option<WlKeyboard>,
    focus: Option<WlSurface>,
    shift: [bool; 2],
    /// keys per second, delay in ms (wl_keyboard.repeat_info; labwc's defaults until it says)
    repeat: (i32, i32),
}

impl Default for Kbd {
    fn default() -> Self {
        Kbd { kb: None, focus: None, shift: [false; 2], repeat: (25, 600) }
    }
}

impl Kbd {
    pub fn release(&mut self) {
        if let Some(kb) = self.kb.take() {
            if kb.version() >= 3 {
                kb.release();
            }
        }
        self.focus = None;
        stop_repeat();
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        st: &mut Self,
        _: &WlKeyboard,
        ev: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_keyboard::Event::Keymap { .. } => {} // the fd closes as it drops
            wl_keyboard::Event::Enter { surface, .. } => {
                st.kbd.focus = Some(surface.clone());
                if let Some(l) = st.shared.find(&surface) {
                    l.set_active(true);
                }
            }
            wl_keyboard::Event::Leave { surface, .. } => {
                stop_repeat();
                st.kbd.shift = [false; 2];
                if st.kbd.focus.as_ref() == Some(&surface) {
                    st.kbd.focus = None;
                }
                if let Some(l) = st.shared.find(&surface) {
                    l.set_active(false);
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => st.kbd.repeat = (rate, delay),
            wl_keyboard::Event::Key { key, state, .. } => {
                let down = matches!(state, WEnum::Value(KeyState::Pressed));
                if let Some(i) = SHIFT.iter().position(|&c| c == key) {
                    st.kbd.shift[i] = down;
                }
                let Some(text) = text(key, st.kbd.shift.iter().any(|&s| s)) else { return };
                let Some(l) = st.kbd.focus.as_ref().and_then(|s| st.shared.find(s)) else { return };
                if down {
                    let ev = KeyEv { text, kind: KeyKind::Press };
                    if repeats(key) {
                        start_repeat(&l, key, ev.clone(), st.kbd.repeat);
                    } else {
                        stop_repeat();
                    }
                    deliver(&l, &ev);
                } else {
                    if REPEAT_KEY.with(|k| k.get()) == key {
                        stop_repeat();
                    }
                    deliver(&l, &KeyEv { text, kind: KeyKind::Release });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(code: u32) -> String {
        text(code, false).map(|s| s.to_string()).unwrap_or_default()
    }

    #[test]
    fn evdev_table() {
        assert_eq!(k(103), String::from(SharedString::from(Key::UpArrow)));
        assert_eq!(k(106), String::from(SharedString::from(Key::RightArrow)));
        for c in [28, 96, 352, 353] {
            assert_eq!(k(c), String::from(SharedString::from(Key::Return)), "{c}");
        }
        for c in [1, 158, 174] {
            assert_eq!(k(c), String::from(SharedString::from(Key::Escape)), "{c}");
        }
        assert_eq!(text(15, true).unwrap(), SharedString::from(Key::Backtab));
        assert_eq!(k(2), "1");
        assert_eq!(k(10), "9");
        assert_eq!(k(11), "0");
        assert_eq!(k(71), "7");
        assert_eq!(k(76), "5");
        assert_eq!(k(79), "1");
        assert_eq!(k(82), "0");
        assert_eq!(k(57), " ");
        assert_eq!(k(30), ""); // letters: not mapped
        assert_eq!(k(172), ""); // Home: labwc's keybind
    }
}
