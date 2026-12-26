//! The page on the GTK thread: its signals go out as JSON lines, the app's commands come in.
use super::*;
use ffi::GError;

pub unsafe extern "C" fn on_uri(_: P, _: P, _: P) {
    emit(serde_json::json!({ "url": text((api().webkit_web_view_get_uri)(view())) }));
    history();
}

pub unsafe extern "C" fn on_title(_: P, _: P, _: P) {
    emit(serde_json::json!({ "title": text((api().webkit_web_view_get_title)(view())) }));
}

pub unsafe extern "C" fn on_progress(_: P, _: P, _: P) {
    emit(serde_json::json!({
        "progress": (api().webkit_web_view_get_estimated_load_progress)(view())
    }));
}

pub unsafe extern "C" fn on_loading(_: P, _: P, _: P) {
    emit(serde_json::json!({ "loading": (api().webkit_web_view_is_loading)(view()) != 0 }));
    history();
}

pub unsafe extern "C" fn on_load_changed(_: P, _: c_int, _: P) {
    history();
}

fn history() {
    let a = api();
    unsafe {
        emit(serde_json::json!({ "history": [
                (a.webkit_web_view_can_go_back)(view()) != 0,
                (a.webkit_web_view_can_go_forward)(view()) != 0
            ] }))
    };
}

/// target=_blank and window.open: one page at a time, so the link opens here, if it is a web page
/// (a page must not run javascript: in the top frame or open file: or data: this way)
pub unsafe extern "C" fn on_create(_: P, action: P, _: P) -> P {
    let a = api();
    let req = (a.webkit_navigation_action_get_request)(action);
    if !req.is_null() {
        let uri = (a.webkit_uri_request_get_uri)(req);
        if !uri.is_null() {
            let u = CStr::from_ptr(uri).to_string_lossy().into_owned();
            if web_page(&u) {
                load_uri(&u);
            }
        }
    }
    std::ptr::null_mut()
}

fn web_page(u: &str) -> bool {
    let scheme = u.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
    matches!(scheme.as_str(), "http" | "https")
}

pub unsafe extern "C" fn on_load_failed(
    _: P,
    _: c_int,
    uri: *const c_char,
    err: *const GError,
    _: P,
) -> c_int {
    let msg = if err.is_null() { String::new() } else { text((*err).message) };
    emit(serde_json::json!({ "error": msg, "failing": text(uri) }));
    0 // WebKit shows its own error page
}

pub unsafe extern "C" fn on_crashed(v: P, reason: c_int, _: P) {
    emit(serde_json::json!({ "crashed": reason }));
    (api().webkit_web_view_reload)(v);
}

/// Runs on the GTK thread: the commands that came in on stdin.
pub unsafe extern "C" fn drain(_: P) -> c_int {
    let msgs: Vec<serde_json::Value> = std::mem::take(&mut *INBOX.lock().unwrap());
    let (a, v) = (api(), view());
    if !jar::ready() {
        // the saved logins go in first; the commands wait for them
        INBOX.lock().unwrap().splice(0..0, msgs);
        return 0;
    }
    for m in msgs {
        if let Some(u) = m["load"].as_str() {
            load_uri(u);
        } else if m.get("back").is_some() {
            (a.webkit_web_view_go_back)(v);
        } else if m.get("forward").is_some() {
            (a.webkit_web_view_go_forward)(v);
        } else if m.get("reload").is_some() {
            (a.webkit_web_view_reload)(v);
        } else if m.get("stop").is_some() {
            (a.webkit_web_view_stop_loading)(v);
        } else if let Some(z) = m["zoom"].as_f64() {
            (a.webkit_web_view_set_zoom_level)(v, z);
        } else if let Some(files) = m["chosen"].as_array() {
            chooser::answer(files);
        }
    }
    0 // G_SOURCE_REMOVE
}

/// Web pages only: no javascript: (would run in the open page) or file: addresses.
fn load_uri(u: &str) {
    let scheme = u.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
    if !matches!(scheme.as_str(), "http" | "https" | "about" | "data") {
        emit(serde_json::json!({ "error": format!("{scheme}: addresses are not opened") }));
        return;
    }
    if let Ok(c) = CString::new(u) {
        unsafe { (api().webkit_web_view_load_uri)(view(), c.as_ptr()) };
    }
}
