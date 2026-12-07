//! In taunus-webview: a page's request for files goes to the app (`{"choose"}`), its answer back to the page
//! (`{"chosen"}`). Only the app can name files, over our stdin.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The request that waits for its answer (a reference of ours), or 0.
static PENDING: AtomicUsize = AtomicUsize::new(0);

pub unsafe extern "C" fn on_run(_: P, request: P, _: P) -> c_int {
    let a = api();
    answer(&[]);
    PENDING.store((a.g_object_ref)(request) as usize, Ordering::SeqCst);
    let multiple = (a.webkit_file_chooser_request_get_select_multiple)(request) != 0;
    emit(serde_json::json!({ "choose": { "multiple": multiple } }));
    1 // no dialog of GTK's own
}

/// No files: cancelled.
pub unsafe fn answer(files: &[serde_json::Value]) {
    let request = PENDING.swap(0, Ordering::SeqCst) as P;
    if request.is_null() {
        return;
    }
    let a = api();
    let files: Vec<CString> = files.iter().filter_map(|f| CString::new(f.as_str()?).ok()).collect();
    if files.is_empty() {
        (a.webkit_file_chooser_request_cancel)(request);
    } else {
        let mut list: Vec<*const c_char> = files.iter().map(|f| f.as_ptr()).collect();
        list.push(std::ptr::null());
        (a.webkit_file_chooser_request_select_files)(request, list.as_ptr());
    }
    (a.g_object_unref)(request);
}
