//! Google's sign-in page for Accounts, in the browser widget.
use crate::{Backend, SettingsWindow, Theme, WebPage};
use slint::ComponentHandle;
use std::cell::RefCell;
use taunus_i18n::t;

thread_local! {
    /// Google's sign-in page, while there is one
    static WEB: RefCell<Option<taunus_browser::WebView>> = const { RefCell::new(None) };
}

/// Shows `url` in the browser widget (a private session: what is logged in to is forgotten
/// afterwards).
pub fn start_web(ui: &SettingsWindow, url: &str) {
    if WEB.with(|w| w.borrow().is_some()) {
        return;
    }
    match taunus_browser::WebView::new_private(url) {
        Ok(web) => {
            web.set_zoom(ui.global::<Theme>().get_text_scale() as f64);
            taunus_browser::bind!(ui, web);
            WEB.with(|w| *w.borrow_mut() = Some(web));
        }
        Err(e) => {
            let b = ui.global::<Backend>();
            b.set_acc_login_stage("error".into());
            b.set_acc_error(t!("accounts.page-error", e).into());
        }
    }
}

/// Ends the page: the engine goes away with the last handle, and the widget's callbacks hold
/// handles, so they are replaced by empty ones.
pub fn stop_web(ui: &SettingsWindow) {
    let had = WEB.with(|w| w.borrow_mut().take().is_some());
    if !had {
        return;
    }
    let p = ui.global::<WebPage>();
    p.on_load(|_| {});
    p.on_back(|| {});
    p.on_forward(|| {});
    p.on_reload(|| {});
    p.on_stop(|| {});
    p.on_pointer(|_, _, _, _| {});
    p.on_scroll(|_, _, _, _| {});
    p.on_key(|_, _| {});
    p.on_text(|_| {});
    p.on_resized(|_, _| {});
    p.set_frame(Default::default());
    p.set_url("".into());
    p.set_title("".into());
    p.set_loading(false);
    p.set_can_back(false);
    p.set_can_forward(false);
    p.set_progress(0.0);
    p.set_editing(false);
    p.set_error("".into());
}
