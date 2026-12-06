//! Hello: the smallest Taunus app. Only `taunus-app` is used.
use taunus_app::{App, Context, ComponentHandle};

taunus_app::main!(HelloApp, HelloWindow);

struct HelloApp;

impl App for HelloApp {
    type Window = HelloWindow;

    fn create(ui: &HelloWindow, _cx: &Context) -> HelloApp {
        let weak = ui.as_weak();
        ui.global::<Hello>().on_greet(move || {
            let ui = weak.unwrap();
            let h = ui.global::<Hello>();
            h.set_count(h.get_count() + 1);
        });
        HelloApp
    }

    // kept when the shell ends the app; back when it is opened again from Recents
    fn save_state(&self, ui: &HelloWindow) -> Option<taunus_app::serde_json::Value> {
        Some(taunus_app::json!({ "count": ui.global::<Hello>().get_count() }))
    }

    fn restore_state(&mut self, ui: &HelloWindow, state: taunus_app::serde_json::Value) {
        ui.global::<Hello>().set_count(state["count"].as_i64().unwrap_or(0) as i32);
    }
}
