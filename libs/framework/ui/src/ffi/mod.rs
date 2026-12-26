//! The C interface (`tui_*`) Ruby (Fiddle) and C# (P/Invoke) call. Values cross as UTF-8 JSON (convert.rs); a
//! string this library returns is the caller's, freed with `tui_free`. Calls come from the UI thread (the one that
//! made the first `tui_load`), except `tui_later`. A failed call returns 0 / NULL and `tui_last_error` says why.
//! Program code is reached through the one dispatch function: `dispatch(user, args_json) -> result_json` with the
//! `user` number the program chose (a callback, a timer, a `later` block).
use i_slint_compiler::langtype::Type;
use serde_json::Value as J;
use slint::ComponentHandle;
use slint_interpreter::{ComponentDefinition, ComponentInstance, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::path::Path;

mod loop_;
mod models;
mod window;

pub type Dispatch = extern "C" fn(u64, *const c_char) -> *const c_char;

pub(crate) struct Window {
    pub(crate) ui: ComponentInstance,
    pub(crate) def: ComponentDefinition,
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) windows: HashMap<u64, Window>,
    pub(crate) timers: HashMap<u64, slint::Timer>,
    pub(crate) next: u64,
    pub(crate) started: bool,
    pub(crate) shot: Option<taunus_theme::shot::Shot>,
}

thread_local! {
    pub(crate) static STATE: RefCell<State> = RefCell::new(State { next: 1, ..Default::default() });
    pub(crate) static ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

static DISPATCH: std::sync::OnceLock<Dispatch> = std::sync::OnceLock::new();

pub(crate) fn fail<T: Default>(e: impl Into<String>) -> T {
    ERROR.with(|x| *x.borrow_mut() = Some(e.into()));
    T::default()
}

pub(crate) fn out(j: &J) -> *mut c_char {
    CString::new(j.to_string()).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

pub(crate) unsafe fn text<'a>(p: *const c_char) -> Option<&'a str> {
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_str().ok()).flatten()
}

pub(crate) unsafe fn json(p: *const c_char) -> Result<J, String> {
    serde_json::from_str(unsafe { text(p) }.unwrap_or("null")).map_err(|e| format!("bad JSON: {e}"))
}

/// Calls the program; its answer as JSON (null when it gave none).
pub(crate) fn call_out(user: u64, args: &J) -> J {
    let Some(f) = DISPATCH.get() else { return J::Null };
    let a = CString::new(args.to_string()).unwrap_or_default();
    let r = f(user, a.as_ptr());
    unsafe { text(r) }.and_then(|s| serde_json::from_str(s).ok()).unwrap_or(J::Null)
}

pub(crate) fn with<T: Default>(h: u64, f: impl FnOnce(&Window) -> Result<T, String>) -> T {
    let w =
        STATE.with(|s| s.borrow().windows.get(&h).map(|w| (w.ui.clone_strong(), w.def.clone())));
    match w {
        Some((ui, def)) => f(&Window { ui, def }).unwrap_or_else(fail),
        None => fail(format!("no window {h}")),
    }
}

/// The declared type of a property, callback or function (`Invalid` when it is not known).
pub(crate) fn type_of(w: &Window, global: Option<&str>, n: &str) -> Type {
    let found = match global {
        None => w.def.properties_and_callbacks().find(|(k, _)| *k == n).map(|(_, (t, _))| t),
        Some(g) => w
            .def
            .global_properties_and_callbacks(g)
            .and_then(|mut it| it.find(|(k, _)| *k == n).map(|(_, (t, _))| t)),
    };
    found.unwrap_or(Type::Invalid)
}

pub(crate) fn signature(t: &Type) -> (Vec<Type>, Type) {
    match t {
        Type::Callback(f) | Type::Function(f) => (f.args.clone(), f.return_type.clone()),
        _ => (vec![], Type::Invalid),
    }
}

#[no_mangle]
pub extern "C" fn tui_version() -> u32 {
    1
}

#[no_mangle]
pub extern "C" fn tui_set_dispatch(f: Dispatch) {
    let _ = DISPATCH.set(f);
}

#[no_mangle]
pub extern "C" fn tui_last_error() -> *mut c_char {
    ERROR
        .with(|e| e.borrow_mut().take())
        .and_then(|e| CString::new(e).ok())
        .map_or(std::ptr::null_mut(), CString::into_raw)
}

/// # Safety
/// `p` came from this library, once.
#[no_mangle]
pub unsafe extern "C" fn tui_free(p: *mut c_char) {
    if !p.is_null() {
        drop(unsafe { CString::from_raw(p) });
    }
}
