//! What an app implements (`App`) and what the framework tells it (`Context`).
use slint::ComponentHandle;

/// What the framework tells the app about itself.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    /// The manifest's `app-id`.
    pub app_id: &'static str,
}

impl Context {
    #[doc(hidden)]
    pub fn new(app_id: &'static str) -> Context {
        Context { app_id }
    }

    /// The screen is a TV driven by a remote (the UI adapts by itself; this is for the rare app
    /// that must know).
    pub fn is_tv(&self) -> bool {
        taunus_core::form::form_factor() == taunus_core::form::FormFactor::Tv
    }
}

/// An app: one window and what it does. The framework creates the window, sets everything up, calls
/// [`App::create`] once on the UI thread and runs the event loop; the returned value lives until
/// the app ends.
pub trait App: Sized + 'static {
    /// The window component (the one `main!` is given).
    type Window: ComponentHandle + 'static;

    fn create(ui: &Self::Window, cx: &Context) -> Self;

    /// What to keep when the shell ends the app (it comes back with it from Recents): saved on
    /// SIGTERM and every few seconds when it changed, so keep it small and quick.
    /// None: nothing to keep.
    ///
    /// ```ignore
    /// fn save_state(&self, ui: &HelloWindow) -> Option<taunus_app::serde_json::Value> {
    ///     Some(taunus_app::json!({ "page": ui.get_page() }))
    /// }
    /// ```
    fn save_state(&self, _ui: &Self::Window) -> Option<serde_json::Value> {
        None
    }

    /// Started again from Recents: what `save_state` gave last (right after `create`).
    fn restore_state(&mut self, _ui: &Self::Window, _state: serde_json::Value) {}
}
