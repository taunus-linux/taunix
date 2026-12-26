//! An interpreted window gets the focus engine as a compiled one does: arrows move between the
//! theme's widgets (found by the element ids the debug info keeps) and OK presses the focused
//! button.
use slint::platform::Key;
use slint::ComponentHandle;
use slint_interpreter::Value;
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

fn key(k: Key) -> String {
    slint::SharedString::from(k).to_string()
}

#[test]
fn arrows_and_ok_reach_the_button() {
    std::env::set_var("TAUNUS_SHOT", std::env::temp_dir().join("taunus-ui-keys.png"));
    std::env::set_var("TAUNUS_LANG", "en");
    let _shot = taunus_theme::shot::begin().expect("software platform");
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../apps/hello");
    let def = taunus_ui::compile::compile(
        &app.join("ui/app.slint"),
        None,
        Some(&app.join("lang")),
        "org.taunus.Hello",
    )
    .unwrap();
    let ui = def.create().unwrap();
    // as ffi/window.rs does; without it Slint picks by $LANG (none in CI: keys)
    taunus_theme::follow_language();
    taunus_ui::platform::attach(&ui);
    let greeted = Rc::new(Cell::new(0));
    let g = greeted.clone();
    ui.set_global_callback("Hello", "greet", move |_| {
        g.set(g.get() + 1);
        Value::Void
    })
    .unwrap();
    ui.show().unwrap();
    let w = ui.window();
    let settle = || {
        for _ in 0..3 {
            slint::platform::update_timers_and_animations();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    // the first key shows focus where it starts: the first row
    taunus_focus::send_key(w, &key(Key::DownArrow));
    settle();
    assert!(taunus_focus::keys_visible());
    assert_eq!(taunus_focus::focused_label(w).as_deref(), Some("Greetings"));
    taunus_focus::send_key(w, &key(Key::DownArrow));
    settle();
    assert_eq!(taunus_focus::focused_label(w).as_deref(), Some("Say hello"));
    taunus_focus::send_key(w, &key(Key::Return));
    settle();
    assert_eq!(greeted.get(), 1);
}
