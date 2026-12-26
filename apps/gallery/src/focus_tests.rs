//! The focus engine (taunus-focus) on real Slint windows, software renderer, no display.
use super::*;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

struct P(Rc<MinimalSoftwareWindow>);
impl slint::platform::Platform for P {
    fn create_window_adapter(
        &self,
    ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }

    // Timers and animations run on the tests' own clock, so load cannot change which of them fire.
    fn duration_since_start(&self) -> Duration {
        CLOCK.with(Cell::get)
    }
}

/// The virtual time that passes per frame.
const FRAME: Duration = Duration::from_millis(16);

thread_local! {
    static CLOCK: Cell<Duration> = Cell::default();
    static BACKS: Rc<Cell<u32>> = Rc::default();
    static WIN: Rc<MinimalSoftwareWindow> = {
        let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(P(win.clone()))).unwrap();
        win.set_size(slint::PhysicalSize::new(1280, 800));
        win
    };
}

fn show<C: ComponentHandle>(new: impl FnOnce() -> C, keys_first: bool) -> C {
    WIN.with(|_| ());
    let ui = new();
    // the tests read English texts; Slint would pick by $LANG (none in CI: keys)
    slint::select_bundled_translation(taunus_i18n::DEFAULT).unwrap();
    ui.show().unwrap();
    ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    taunus_focus::install_hook();
    let backs = BACKS.with(|b| b.clone());
    taunus_focus::register(ui.window(), keys_first, |_| {}, move || backs.set(backs.get() + 1));
    tick(ui.window());
    ui
}

fn draw(w: &slint::Window) {
    w.request_redraw();
    WIN.with(|win| {
        win.draw_if_needed(|r| {
            let mut buf = vec![slint::Rgb8Pixel::default(); 1280 * 800];
            r.render(&mut buf, 1280);
        })
    });
}

/// A few frames. Each draws before timers run: a changed model is laid out before the engine's
/// timers look at it (rows keep their old places until then).
fn tick(w: &slint::Window) {
    for _ in 0..4 {
        draw(w);
        CLOCK.with(|c| c.set(c.get() + FRAME));
        slint::platform::update_timers_and_animations();
    }
    draw(w);
}

fn key(w: &slint::Window, k: Key) {
    taunus_focus::send_key(w, &slint::SharedString::from(k));
    tick(w);
}

fn keys(w: &slint::Window, ks: &[Key]) {
    for &k in ks {
        key(w, k);
    }
}

fn at(w: &slint::Window) -> String {
    taunus_focus::focused_label(w).unwrap_or_default()
}

fn tap(w: &slint::Window, x: f32, y: f32) {
    let position = slint::LogicalPosition::new(x, y);
    w.dispatch_event(WindowEvent::PointerMoved { position });
    w.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
    w.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
    tick(w);
}

#[test]
fn grid_moves_edges_and_skips_hidden() {
    let ui = show(|| FocusGrid::new().unwrap(), true);
    let w = ui.window();
    assert_eq!(at(w), "0", "first stop by default");
    keys(w, &[Key::RightArrow, Key::DownArrow]);
    assert_eq!(at(w), "4");
    keys(w, &[Key::RightArrow, Key::RightArrow]);
    assert_eq!(at(w), "5", "no wrap at the edge");
    keys(w, &[Key::DownArrow, Key::DownArrow]);
    assert_eq!(at(w), "8", "hidden, transparent and disabled stops are skipped");
    keys(w, &[Key::LeftArrow, Key::DownArrow]);
    assert_eq!(at(w), "7");
    assert_eq!(BACKS.with(|b| b.get()), 0);
}

#[test]
fn pointer_hides_and_first_key_shows_without_moving() {
    let ui = show(|| FocusGrid::new().unwrap(), false);
    let w = ui.window();
    tap(w, 170.0, 170.0);
    assert!(!taunus_focus::keys_visible());
    key(w, Key::RightArrow);
    assert!(taunus_focus::keys_visible());
    assert_eq!(at(w), "4", "the first key shows the focus where the tap was");
    key(w, Key::RightArrow);
    assert_eq!(at(w), "5");
}

#[test]
fn panes_scroll_and_back() {
    let ui = show(|| FocusPanes::new().unwrap(), true);
    let w = ui.window();
    assert_eq!(at(w), "s1", "the selected row by default");
    key(w, Key::RightArrow);
    assert_eq!(at(w), "c0", "into a pane: its first stop, not the row level with the sidebar's");
    for _ in 0..9 {
        key(w, Key::DownArrow);
    }
    assert_eq!(at(w), "c9", "rows scrolled out of view are reached");
    // the engine's scroll animation reads the real clock
    std::thread::sleep(Duration::from_millis(400));
    tick(w);
    assert!(ui.get_scrolled() > 150.0, "the list scrolled: {}", ui.get_scrolled());
    key(w, Key::LeftArrow);
    assert_eq!(at(w), "s1", "Left enters the sidebar at its selected row");
    key(w, Key::RightArrow);
    assert_eq!(at(w), "c9", "and Right returns to the row used last");
    key(w, Key::Escape);
    assert_eq!(at(w), "s1", "Back in the pane: the selected sidebar row");
    key(w, Key::Escape);
    assert_eq!(BACKS.with(|b| b.get()), 1, "Back outside the pane: the window's fallback");
}

#[test]
fn trap_enters_wraps_and_returns() {
    let ui = show(|| FocusModal::new().unwrap(), true);
    let w = ui.window();
    key(w, Key::RightArrow);
    assert_eq!(at(w), "open");
    key(w, Key::Return);
    assert!(ui.get_open());
    assert_eq!(at(w), "a", "focus enters the popup");
    keys(w, &[Key::Tab, Key::Tab]);
    assert_eq!(at(w), "a", "Tab wraps inside the trap");
    keys(w, &[Key::LeftArrow, Key::UpArrow]);
    assert_eq!(at(w), "a", "nothing outside the trap is reachable");
    key(w, Key::Escape);
    assert!(!ui.get_open());
    assert_eq!(at(w), "open", "back on the opener");
    assert_eq!(BACKS.with(|b| b.get()), 0);
}

#[test]
fn removed_row_gives_way_to_its_neighbour() {
    let ui = show(|| FocusRows::new().unwrap(), true);
    let rows = Rc::new(slint::VecModel::from(
        (0..5).map(|i| slint::SharedString::from(format!("r{i}"))).collect::<Vec<_>>(),
    ));
    ui.set_rows(rows.clone().into());
    let w = ui.window();
    tick(w);
    taunus_focus::settle(w);
    keys(w, &[Key::DownArrow, Key::DownArrow]);
    assert_eq!(at(w), "r2");
    rows.remove(2);
    tick(w);
    taunus_focus::settle(w);
    assert_eq!(at(w), "r3");
}

#[test]
fn removed_row_in_a_scrolled_list_gives_way_to_its_neighbour() {
    let ui = show(|| FocusRows::new().unwrap(), true);
    let rows = Rc::new(slint::VecModel::from(
        (0..5).map(|i| slint::SharedString::from(format!("r{i}"))).collect::<Vec<_>>(),
    ));
    ui.set_rows(rows.clone().into());
    let w = ui.window();
    tick(w);
    taunus_focus::settle(w);
    keys(w, &[Key::DownArrow, Key::DownArrow]);
    assert_eq!(at(w), "r2");
    // scrolled without the engine looking
    ui.set_scrolled(120.0);
    draw(w);
    rows.remove(2);
    tick(w);
    taunus_focus::settle(w);
    assert_eq!(at(w), "r3");
}

#[test]
fn text_input_keeps_its_caret_and_lets_go_at_the_ends() {
    let ui = show(|| FocusText::new().unwrap(), true);
    let w = ui.window();
    key(w, Key::DownArrow);
    assert_eq!(at(w), "field");
    key(w, Key::DownArrow);
    assert_eq!(at(w), "below", "single line: Down leaves");
    key(w, Key::UpArrow);
    assert_eq!(at(w), "field");
    key(w, Key::LeftArrow);
    assert_eq!(at(w), "field", "the caret moves first");
    keys(w, &[Key::LeftArrow, Key::LeftArrow, Key::UpArrow]);
    assert_eq!(at(w), "above");
}

#[test]
fn time_picker_edits_by_remote() {
    let ui = show(|| FocusTime::new().unwrap(), true);
    let w = ui.window();
    let weak = ui.as_weak();
    ui.global::<Focus>().on_step(move |d| {
        let d = match d {
            FocusDir::Up => taunus_focus::Dir::Up,
            FocusDir::Down => taunus_focus::Dir::Down,
            FocusDir::Left => taunus_focus::Dir::Left,
            FocusDir::Right => taunus_focus::Dir::Right,
        };
        weak.upgrade().is_some_and(|ui| taunus_focus::step(ui.window(), d))
    });
    assert_eq!(at(w), "Hours");
    key(w, Key::UpArrow);
    assert_eq!((at(w).as_str(), ui.get_hour()), ("Hours", 7), "not editing: Up is navigation");
    keys(w, &[Key::Return, Key::UpArrow, Key::DownArrow, Key::DownArrow]);
    assert_eq!(ui.get_hour(), 6, "editing: Up/Down change the number");
    keys(w, &[Key::DownArrow; 7]);
    assert_eq!(ui.get_hour(), 23, "wraps");
    keys(w, &[Key::RightArrow, Key::UpArrow]);
    assert_eq!((at(w).as_str(), ui.get_minute()), ("Minutes", 31), "Right edits the next number");
    keys(w, &[Key::RightArrow, Key::RightArrow, Key::DownArrow]);
    assert_eq!((at(w).as_str(), ui.get_second()), ("Seconds", 59), "the last number stays");
    keys(w, &[Key::LeftArrow, Key::Escape]);
    assert_eq!(at(w), "Minutes");
    assert_eq!(BACKS.with(|b| b.get()), 0, "Back ends editing, nothing more");
    key(w, Key::DownArrow);
    assert_eq!((at(w).as_str(), ui.get_minute()), ("after", 31), "navigation again");
    keys(w, &[Key::UpArrow, Key::Return, Key::UpArrow, Key::Return, Key::UpArrow]);
    assert_eq!((at(w).as_str(), ui.get_minute()), ("Minutes", 32), "OK ends editing too");
}

#[test]
fn a_press_on_a_wheel_holds_the_scrollers() {
    let ui = show(|| FocusTime::new().unwrap(), false);
    let w = ui.window();
    let weak = ui.as_weak();
    taunus_focus::set_hold(w, move |v| {
        if let Some(ui) = weak.upgrade() {
            ui.global::<Focus>().set_hold(v);
        }
    });
    // the hours wheel is the first of the three, centred at the top; "after" is the row below the
    // picker
    taunus_focus::pointer(w, slint::LogicalPosition::new(420., 120.));
    assert!(ui.global::<Focus>().get_hold(), "a press on a wheel holds");
    taunus_focus::release(w);
    assert!(!ui.global::<Focus>().get_hold(), "released");
    taunus_focus::pointer(w, slint::LogicalPosition::new(640., 290.));
    assert!(!ui.global::<Focus>().get_hold(), "a press elsewhere does not");
}
