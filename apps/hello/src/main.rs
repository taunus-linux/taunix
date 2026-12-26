//! Hello: the smallest Taunus app. Only `taunus-app` is used.
use taunus_app::serde_json::Value;
use taunus_app::{App, ComponentHandle, Context};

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
    fn save_state(&self, ui: &HelloWindow) -> Option<Value> {
        Some(taunus_app::json!({ "count": ui.global::<Hello>().get_count() }))
    }

    fn restore_state(&mut self, ui: &HelloWindow, state: Value) {
        match saved_count(&state) {
            Some(count) => ui.global::<Hello>().set_count(count),
            None => eprintln!("taunus-hello: unusable saved state: {state}"),
        }
    }
}

// the state comes from a file: None when it holds no count that fits
fn saved_count(state: &Value) -> Option<i32> {
    state["count"].as_i64().and_then(|n| i32::try_from(n).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use taunus_app::json;

    #[test]
    fn only_a_count_that_fits_is_restored() {
        assert_eq!(saved_count(&json!({ "count": 7 })), Some(7));
        assert_eq!(saved_count(&json!({ "count": 4_294_967_297_i64 })), None);
        assert_eq!(saved_count(&json!({ "count": "7" })), None);
        assert_eq!(saved_count(&json!({})), None);
    }
}
