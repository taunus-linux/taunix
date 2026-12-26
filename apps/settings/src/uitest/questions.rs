//! What asks before it does something, and popups above the on-screen keyboard.
use super::*;

/// The on-screen keyboard's top edge in these tests.
const KEYBOARD_Y: f32 = 420.0;

#[test]
fn removing_a_computer_asks_first() {
    let r = rig();
    let b = r.ui.global::<Backend>();
    let removed: Rc<RefCell<Vec<String>>> = Rc::default();
    let g = removed.clone();
    b.on_remove_key(move |id| g.borrow_mut().push(id.to_string()));
    let key = KeyRow { id: "k1".into(), name: "laptop".into(), fingerprint: "ab:cd".into() };
    for (answer, want) in [("Cancel", 0), ("Remove", 1)] {
        b.set_dev_key_ask(key.clone());
        r.wait(300);
        r.shot("developer-remove");
        r.press(Key::DownArrow); // shows the focus
        if r.focus() != answer {
            r.press(Key::RightArrow);
        }
        assert_eq!(r.focus(), answer);
        r.press(Key::Return);
        assert_eq!(b.get_dev_key_ask().id, "", "{answer} closes it");
        assert_eq!(removed.borrow().len(), want, "{answer}");
    }
}

#[test]
fn removing_an_account_asks_first() {
    let r = rig_as(true);
    let b = r.ui.global::<Backend>();
    b.set_page(9);
    let removed: Rc<Cell<u32>> = Rc::default();
    let g = removed.clone();
    b.on_acc_remove(move |_| g.set(g.get() + 1));
    b.set_acc_removing(true);
    r.wait(480);
    r.shot("account-remove");
    assert_eq!(r.focus(), "Cancel", "the safe answer first");
    r.press(Key::Escape);
    assert!(!b.get_acc_removing());
    assert_eq!(removed.get(), 0);
}

/// Every account form at every text size: its buttons stay above the keyboard.
#[test]
fn account_forms_end_above_the_keyboard() {
    for scale in [1.0, 1.5] {
        for kind in ["claude", "icloud", "caldav", "ics", "homeassistant", "ollama"] {
            let r = rig();
            let b = r.ui.global::<Backend>();
            let t = r.ui.global::<Theme>();
            b.set_page(9);
            b.set_acc_online(true);
            b.set_acc_kind(kind.into());
            b.set_acc_view("form".into());
            t.set_text_scale(scale);
            r.wait(200); // the keyboard watcher's first look
            t.set_keyboard_w(1280.0);
            t.set_keyboard_y(KEYBOARD_Y);
            t.set_keyboard_h(800.0 - KEYBOARD_Y);
            r.wait(400);
            if let Some(d) = shots() {
                r.png(&format!("{d}/typing-{kind}-{scale}.png"));
            }
            // right above the keyboard: the scrim in the middle as beside the card, not the card
            let px = r.draw();
            let at = |x: usize, y: usize| px[y * 1280 + x];
            let (gap, beside) = (KEYBOARD_Y as usize - 6, 300);
            let (a, c) = (at(640, gap), at(beside, gap));
            assert!(
                a.r.abs_diff(c.r) < 24 && a.g.abs_diff(c.g) < 24,
                "{kind} at {scale}: the card reaches the keyboard"
            );
        }
    }
}
