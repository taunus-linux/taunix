//! The windows of this app that the dump and the bounds overlay know about.
use crate::{bounds, tree};
use slint::ComponentHandle;
use std::cell::RefCell;

/// Calls its argument with the window, if that still exists.
type WithWindow = Box<dyn Fn(&mut dyn FnMut(&slint::Window))>;

/// A registered window: its name in dumps and how to reach it (weak: windows may go away).
struct Entry {
    name: String,
    get: WithWindow,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
}

/// Make a window known to the dump and draw the layout bounds on it when they are on.
pub fn register<C: ComponentHandle + 'static>(name: &str, component: &C) {
    let weak = component.as_weak();
    let overlay_weak = weak.clone();
    bounds::attach(
        component.window(),
        Box::new(move || {
            let c = overlay_weak.upgrade()?;
            let win = c.window();
            let s = win.size();
            Some((tree::bounds(win), (s.width, s.height), win.scale_factor()))
        }),
    );
    WINDOWS.with(|w| {
        w.borrow_mut().push(Entry {
            name: name.into(),
            get: Box::new(move |f| {
                if let Some(c) = weak.upgrade() {
                    f(c.window());
                }
            }),
        })
    });
}

/// Every registered window that is shown, as markup (one block per window).
pub fn dump_all(app: &str) -> String {
    let mut out = String::new();
    WINDOWS.with(|w| {
        for e in w.borrow().iter() {
            (e.get)(&mut |win| {
                if win.is_visible() {
                    out += &tree::dump(win, app, &e.name);
                    out.push('\n');
                }
            });
        }
    });
    out
}

/// Ask every registered window to draw again (the bounds overlay was switched).
pub(crate) fn redraw_all() {
    WINDOWS.with(|w| {
        for e in w.borrow().iter() {
            (e.get)(&mut |win| win.request_redraw());
        }
    });
}
