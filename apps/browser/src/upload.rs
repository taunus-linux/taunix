//! A page's upload field: the engine asks, the system's file chooser answers (docs/FILES.md).
use crate::{WebView, VIEWS};
use taunus_fs::chooser::{choose, Mode, Request};

/// From the engine's reader thread.
pub(crate) fn ask(id: u64, multiple: bool) {
    std::thread::spawn(move || {
        let request = Request {
            mode: if multiple { Mode::OpenMany } else { Mode::Open },
            ..Default::default()
        };
        let paths = choose(&request).unwrap_or_else(|e| {
            eprintln!("taunus-browser: {e}");
            None
        });
        let paths: Vec<String> = paths
            .into_iter()
            .flatten()
            .filter_map(|p| p.into_os_string().into_string().ok())
            .collect();
        let _ = slint::invoke_from_event_loop(move || {
            let inner = VIEWS
                .with(|v| v.borrow().iter().find(|(i, _)| *i == id).and_then(|(_, w)| w.upgrade()));
            // none chosen: the engine cancels the page's request
            if let Some(inner) = inner {
                WebView(inner).send(serde_json::json!({ "chosen": paths }));
            }
        });
    });
}
