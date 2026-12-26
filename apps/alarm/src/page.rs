//! The one thing the app keeps itself: which page was open.
use crate::{AlarmWindow, Clock};
use slint::ComponentHandle;
use std::cell::RefCell;

/// Alarms, timer, stopwatch (`Clock.page`).
const PAGES: std::ops::Range<i64> = 0..3;

thread_local! {
    static SAVE_PAGE: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// The saved page; the first one when there is none or it is not a page.
fn page_from(saved: Option<&serde_json::Value>) -> i32 {
    saved.and_then(|v| v["page"].as_i64()).filter(|p| PAGES.contains(p)).unwrap_or(0) as i32
}

pub fn save() {
    SAVE_PAGE.with(|f| f.borrow().as_ref().map(|f| f()));
}

/// Back on the page it was on (also after being ended in the background), and save it on ending.
pub fn restore(ui: &AlarmWindow) {
    let saved = taunus_core::lifecycle::load_state("alarm");
    ui.global::<Clock>().set_page(page_from(saved.as_ref()));
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| {
            save();
            taunus_core::lifecycle::exit();
        });
    });
    let weak = ui.as_weak();
    SAVE_PAGE.with(|f| {
        *f.borrow_mut() = Some(Box::new(move || {
            if let Some(ui) = weak.upgrade() {
                taunus_core::lifecycle::save_state(
                    "alarm",
                    &serde_json::json!({ "page": ui.global::<Clock>().get_page() }),
                );
            }
        }))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_page_that_does_not_exist_opens_the_first() {
        assert_eq!(page_from(None), 0);
        assert_eq!(page_from(Some(&serde_json::json!({ "page": 2 }))), 2);
        for bad in [-1, 3, 1_i64 << 32] {
            assert_eq!(page_from(Some(&serde_json::json!({ "page": bad }))), 0);
        }
    }
}
