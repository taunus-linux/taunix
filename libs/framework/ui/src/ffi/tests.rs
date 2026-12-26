//! The C boundary: what the program hands over is checked.
use super::models::*;
use super::window::{tui_get, tui_load};
use super::*;

fn error() -> String {
    let p = tui_last_error();
    assert!(!p.is_null(), "no error recorded");
    let e = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_owned();
    unsafe { tui_free(p) };
    e
}

#[test]
fn text_that_is_not_utf8_is_refused() {
    let bad = c"\xff";
    assert_eq!(unsafe { tui_model_new(bad.as_ptr()) }, 0);
    assert!(error().contains("UTF-8"));
    assert!(unsafe { tui_get(1, bad.as_ptr(), c"title".as_ptr()) }.is_null());
    assert!(error().contains("UTF-8"));
    let (ui, id) = (c"app.slint".as_ptr(), c"org.taunus.Test".as_ptr());
    assert_eq!(unsafe { tui_load(ui, bad.as_ptr(), std::ptr::null(), id) }, 0);
    assert!(error().contains("UTF-8"));
}

#[test]
fn only_minus_one_asks_for_every_row() {
    let id = unsafe { tui_model_new(c"[1, 2]".as_ptr()) };
    let all = tui_model_get(id, -1);
    assert_eq!(unsafe { CStr::from_ptr(all) }.to_str(), Ok("[1,2]"));
    unsafe { tui_free(all) };
    assert!(tui_model_get(id, -2).is_null());
    assert_eq!(error(), "no row -2");
    tui_model_free(id);
}
