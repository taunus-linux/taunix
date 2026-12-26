//! [`bind!`](crate::bind): the Rust side of `ui/webview.slint`.

/// Wires a [`WebView`] to the `WebPage` global and `WebView` element of a Slint window (one per
/// window). `$ui` is the window (a ComponentHandle), `$view` the WebView. The app's .slint must
/// export `WebPage`.
#[macro_export]
macro_rules! bind {
    ($ui:expr, $view:expr) => {{
        use slint::ComponentHandle as _;
        let view: $crate::WebView = ($view).clone();
        let weak = $ui.as_weak();
        let cursor = $crate::Cursor::new(view.clone(), move |x, y| {
            if let Some(ui) = weak.upgrade() {
                let p = ui.global::<WebPage>();
                p.set_cursor_x(x);
                p.set_cursor_y(y);
            }
        });
        let weak = $ui.as_weak();
        let c = cursor.clone();
        view.on_event(move |ev| {
            let Some(ui) = weak.upgrade() else { return };
            let p = ui.global::<WebPage>();
            match ev {
                $crate::Event::Frame(img) => {
                    p.set_frame(img.clone());
                    c.frame();
                }
                $crate::Event::Url(u) => p.set_url(u.as_str().into()),
                $crate::Event::Title(t) => p.set_title(t.as_str().into()),
                $crate::Event::Progress(x) => p.set_progress(*x),
                $crate::Event::Loading(l) => {
                    p.set_loading(*l);
                    if *l {
                        p.set_error("".into());
                    }
                }
                $crate::Event::History { back, forward } => {
                    p.set_can_back(*back);
                    c.history(*back);
                    p.set_can_forward(*forward);
                }
                $crate::Event::Editing(e) => p.set_editing(*e),
                $crate::Event::Error(e) | $crate::Event::Fatal(e) => p.set_error(e.as_str().into()),
            }
        });
        let p = $ui.global::<WebPage>();
        let v = view.clone();
        p.on_load(move |u| v.load(&u));
        let v = view.clone();
        p.on_back(move || v.back());
        let v = view.clone();
        p.on_forward(move || v.forward());
        let v = view.clone();
        p.on_reload(move || v.reload());
        let v = view.clone();
        p.on_stop(move || v.stop());
        let v = view.clone();
        p.on_pointer(move |k, b, x, y| v.pointer(k, b, x, y));
        let v = view.clone();
        p.on_scroll(move |x, y, dx, dy| v.scroll(x, y, dx, dy));
        let v = view.clone();
        p.on_key(move |t, pressed| v.key(&t, pressed));
        let v = view.clone();
        p.on_text(move |t| v.text(&t));
        let v = view.clone();
        let c = cursor.clone();
        p.on_resized(move |w, h| {
            v.resize(w, h);
            c.resized(w, h);
        });
        p.on_cursor_key(move |t, pressed, repeat| cursor.key(&t, pressed, repeat));
    }};
}
