//! Windows: load, read and write properties, callbacks, functions, show and hide.
use super::*;
use crate::convert::{default_for, from_json, to_json};
use crate::{compile, platform};

/// Compile `ui` and create its window (not shown yet). The first one sets the program up as
/// `taunus_app::main!` does; `component` and `lang` may be NULL.
///
/// # Safety
/// Strings are NUL-terminated UTF-8 or NULL.
#[no_mangle]
pub unsafe extern "C" fn tui_load(
    ui: *const c_char,
    component: *const c_char,
    lang: *const c_char,
    app_id: *const c_char,
) -> u64 {
    let args = (|| unsafe { Ok::<_, String>((text(ui)?, text(component)?, text(lang)?)) })();
    let (ui, component, lang) = match args {
        Ok(a) => a,
        Err(e) => return fail(format!("tui_load: {e}")),
    };
    let (Some(ui), Ok(Some(app_id))) = (ui, unsafe { text(app_id) }) else {
        return fail("tui_load: ui and app_id are needed, in UTF-8");
    };
    let first = STATE.with(|s| !std::mem::replace(&mut s.borrow_mut().started, true));
    if first {
        let shot = taunus_theme::shot::begin();
        STATE.with(|s| s.borrow_mut().shot = shot);
        if let Err(e) = slint::set_xdg_app_id(app_id) {
            eprintln!("taunus-ui: app ID {app_id}: {e}");
        }
    }
    let window = match create(Path::new(ui), component, lang.map(Path::new), app_id) {
        Ok(w) => w,
        Err(e) => return fail(e),
    };
    if first {
        taunus_theme::follow_language();
    }
    platform::attach(&window.ui);
    add(window, first, app_id)
}

fn create(
    ui: &Path,
    component: Option<&str>,
    lang: Option<&Path>,
    app_id: &str,
) -> Result<Window, String> {
    let def = compile::compile(ui, component, lang, app_id)?;
    let ui = def.create().map_err(|e| e.to_string())?;
    Ok(Window { ui, def })
}

/// Keeps the window under a new handle; outside shot mode it gets the wallpaper's colours and
/// devtools.
fn add(window: Window, first: bool, app_id: &str) -> u64 {
    let shooting = STATE.with(|s| s.borrow().shot.is_some());
    if !shooting {
        platform::follow_look(&window.ui);
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let h = s.next;
        s.next += 1;
        if first && !shooting {
            taunus_devtools::register("main", &window.ui);
            taunus_devtools::serve(app_id);
        } else if !shooting {
            taunus_devtools::register(&format!("window-{h}"), &window.ui);
        }
        s.windows.insert(h, window);
        h
    })
}

fn part(p: Vec<String>, c: Vec<String>, f: Vec<String>) -> J {
    serde_json::json!({"properties": p, "callbacks": c, "functions": f})
}

/// `{"properties": [...], "callbacks": [...], "functions": [...], "globals": {name: {same}}}`,
/// names with dashes.
#[no_mangle]
pub extern "C" fn tui_describe(h: u64) -> *mut c_char {
    with(h, |w| {
        let d = &w.def;
        let mut globals = serde_json::Map::new();
        for g in d.globals() {
            let p =
                d.global_properties(&g).map(|i| i.map(|(n, _)| n).collect()).unwrap_or_default();
            let c = d.global_callbacks(&g).map(|i| i.collect()).unwrap_or_default();
            let f = d.global_functions(&g).map(|i| i.collect()).unwrap_or_default();
            globals.insert(g.clone(), part(p, c, f));
        }
        let mut all = part(
            d.properties().map(|(n, _)| n).collect(),
            d.callbacks().collect(),
            d.functions().collect(),
        );
        all["globals"] = J::Object(globals);
        Ok(out(&all))
    })
}

/// # Safety
/// Strings are NUL-terminated UTF-8; `global` may be NULL (the window's own).
#[no_mangle]
pub unsafe extern "C" fn tui_get(
    h: u64,
    global: *const c_char,
    prop: *const c_char,
) -> *mut c_char {
    let (g, n) = match unsafe { target(global, prop) } {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    with(h, |w| {
        let v = match g {
            None => w.ui.get_property(&n),
            Some(g) => w.ui.get_global_property(g, &n),
        };
        v.map(|v| out(&to_json(&v))).map_err(|e| format!("{n}: {e}"))
    })
}

/// # Safety
/// As `tui_get`; `value` is JSON.
#[no_mangle]
pub unsafe extern "C" fn tui_set(
    h: u64,
    global: *const c_char,
    prop: *const c_char,
    value: *const c_char,
) -> i32 {
    let (g, n) = match unsafe { target(global, prop) } {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let j = match unsafe { json(value) } {
        Ok(j) => j,
        Err(e) => return fail(e),
    };
    with(h, |w| {
        let v = from_json(&type_of(w, g, &n), &j).map_err(|e| format!("{n}: {e}"))?;
        match g {
            None => w.ui.set_property(&n, v),
            Some(g) => w.ui.set_global_property(g, &n, v),
        }
        .map(|_| 1)
        .map_err(|e| format!("{n}: {e}"))
    })
}

/// The program handles callback `name`: dispatch(user, [args]) -> its result.
///
/// # Safety
/// As `tui_get`.
#[no_mangle]
pub unsafe extern "C" fn tui_on(
    h: u64,
    global: *const c_char,
    cb: *const c_char,
    user: u64,
) -> i32 {
    let (g, n) = match unsafe { target(global, cb) } {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    with(h, |w| {
        let (_, ret) = signature(&type_of(w, g, &n));
        let f = move |args: &[Value]| -> Value {
            let r = call_out(user, &J::Array(args.iter().map(to_json).collect()));
            from_json(&ret, &r).unwrap_or_else(|e| {
                eprintln!("taunus-ui: the callback's result: {e}");
                default_for(&ret)
            })
        };
        match g {
            None => w.ui.set_callback(&n, f),
            Some(g) => w.ui.set_global_callback(g, &n, f),
        }
        .map(|_| 1)
        .map_err(|e| format!("{n}: {e}"))
    })
}

/// Invoke a callback or function with `args` (a JSON array); its result as JSON.
///
/// # Safety
/// As `tui_get`.
#[no_mangle]
pub unsafe extern "C" fn tui_call(
    h: u64,
    global: *const c_char,
    f: *const c_char,
    args: *const c_char,
) -> *mut c_char {
    let (g, n) = match unsafe { target(global, f) } {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let a = match unsafe { json(args) } {
        Ok(J::Array(a)) => a,
        Ok(J::Null) => vec![],
        Ok(_) => return fail("the arguments are not an array"),
        Err(e) => return fail(e),
    };
    with(h, |w| {
        let (types, _) = signature(&type_of(w, g, &n));
        let args = a
            .iter()
            .enumerate()
            .map(|(i, v)| from_json(types.get(i).unwrap_or(&Type::Invalid), v))
            .collect::<Result<Vec<_>, _>>()?;
        let r = match g {
            None => w.ui.invoke(&n, &args),
            Some(g) => w.ui.invoke_global(g, &n, &args),
        };
        r.map(|v| out(&to_json(&v))).map_err(|e| format!("{n}: {e}"))
    })
}

/// Show the window; 0 when there is none or it cannot be shown.
#[no_mangle]
pub extern "C" fn tui_show(h: u64) -> i32 {
    with(h, |w| w.ui.show().map(|_| 1).map_err(|e| e.to_string()))
}

/// Hide the window (it keeps its handle and state).
#[no_mangle]
pub extern "C" fn tui_hide(h: u64) -> i32 {
    with(h, |w| w.ui.hide().map(|_| 1).map_err(|e| e.to_string()))
}
