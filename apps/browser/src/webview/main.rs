//! taunus-webview: the web engine process of taunus-browser.
//!
//! One GTK4 window holding a WebKitWebView, drawn into the nested compositor of the Slint app that
//! started it (WAYLAND_DISPLAY points there). GTK and WebKit are loaded at runtime (no build-time
//! dependency). Commands come as JSON lines on stdin, page state goes out as JSON lines on stdout:
//!   in:  {"load":url} {"back":1} {"forward":1} {"reload":1} {"stop":1} {"zoom":1.25}
//!   out: {"url":..} {"title":..} {"progress":0.4} {"loading":true} {"history":[back,forward]}
//!        {"crashed":reason}
//!        {"error":text}
//! The process ends when stdin closes (the app went away).
//!
//! Saved logins: the web session lives in memory only (WebKit writes nothing to disk); cookies are
//! kept in $XDG_DATA_HOME/taunus-browser/cookies.enc, encrypted (ChaCha20-Poly1305) with a key from
//! taunus-keyd, which hands it only to this program, untraced, non-dumpable and running only root's
//! code. So the user's other programs can neither read the file, nor get the key, nor read this
//! process (or, with the WebKit helpers installed 0711, the WebKit processes).
#[path = "../engine_env.rs"]
mod engine_env;
taunus_i18n::load!();
mod chooser;
mod ffi;
mod jar;
mod page;

use ffi::{load, Api, GCallback, GList, GValue, P};
use page::{
    drain, on_crashed, on_create, on_load_changed, on_load_failed, on_loading, on_progress,
    on_title, on_uri,
};
use std::ffi::{c_char, c_int, CStr, CString};
use std::io::{BufRead, Write};
use std::sync::{Mutex, OnceLock};

static API: OnceLock<Api> = OnceLock::new();
static VIEW: OnceLock<usize> = OnceLock::new();
static INBOX: Mutex<Vec<serde_json::Value>> = Mutex::new(Vec::new());

fn api() -> &'static Api {
    API.get().unwrap()
}

fn view() -> P {
    *VIEW.get().unwrap() as P
}

fn emit(v: serde_json::Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

fn text(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

fn connect(obj: P, signal: &str, f: GCallback) {
    let s = CString::new(signal).unwrap();
    unsafe {
        (api().g_signal_connect_data)(
            obj,
            s.as_ptr(),
            f,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
}

/// Before anything else: nobody may look inside us, and only known environment goes in.
fn harden() {
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    if std::env::vars_os().all(|(k, _)| engine_env::keep(&k)) {
        return;
    }
    // start over with a clean environment (the dynamic loader has already read the old one)
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new("/proc/self/exe");
    c.args(std::env::args_os().skip(1))
        .env_clear()
        .envs(std::env::vars_os().filter(|(k, _)| engine_env::keep(k)));
    if let Some(a0) = std::env::args_os().next() {
        c.arg0(a0);
    }
    let e = c.exec();
    eprintln!("taunus-webview: {e}");
    std::process::exit(1);
}

fn main() {
    harden();
    // the key comes before any library of the user's session is loaded
    let key = jar::fetch_key();
    let a = match load() {
        Ok(a) => API.get_or_init(|| a),
        Err(e) => {
            eprintln!("taunus-webview: {e}");
            emit(serde_json::json!({ "fatal": e }));
            std::process::exit(1);
        }
    };
    unsafe {
        if (a.gtk_init_check)() == 0 {
            emit(serde_json::json!({ "fatal": "GTK could not connect to the display" }));
            std::process::exit(1);
        }
        // nothing on disk in the clear: the session lives in memory, the cookies are saved
        // encrypted (jar)
        let session = (a.webkit_network_session_new_ephemeral)();
        let win = (a.gtk_window_new)();
        (a.gtk_window_set_decorated)(win, 0);
        let mut val = GValue { g_type: 0, data: [0; 2] };
        (a.g_value_init)(&mut val, 80); // G_TYPE_OBJECT
        (a.g_value_set_object)(&mut val, session);
        let name = c"network-session".as_ptr();
        let v = (a.g_object_new_with_properties)((a.webkit_web_view_get_type)(), 1, &name, &val);
        (a.g_value_unset)(&mut val);
        VIEW.set(v as usize).unwrap();
        let s = (a.webkit_web_view_get_settings)(v);
        (a.webkit_settings_set_enable_smooth_scrolling)(s, 1);
        if std::env::var_os("TAUNUS_WEBVIEW_NO_GPU").is_some() {
            // WEBKIT_HARDWARE_ACCELERATION_POLICY_NEVER
            (a.webkit_settings_set_hardware_acceleration_policy)(s, 1);
        }
        connect(v, "notify::uri", on_uri as GCallback);
        connect(v, "notify::title", on_title as GCallback);
        connect(v, "notify::estimated-load-progress", on_progress as GCallback);
        connect(v, "notify::is-loading", on_loading as GCallback);
        connect(v, "load-changed", on_load_changed as GCallback);
        connect(v, "load-failed", on_load_failed as GCallback);
        connect(v, "create", on_create as GCallback);
        connect(v, "run-file-chooser", chooser::on_run as GCallback);
        connect(v, "web-process-terminated", on_crashed as GCallback);
        (a.gtk_window_set_child)(win, v);
        (a.gtk_window_fullscreen)(win);
        (a.gtk_window_present)(win);
        if let Some(u) = std::env::args().nth(1) {
            INBOX.lock().unwrap().push(serde_json::json!({ "load": u }));
        }
        jar::open(key, (a.webkit_network_session_get_cookie_manager)(session));
    }
    std::thread::spawn(|| {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(v) = serde_json::from_str(&line) {
                INBOX.lock().unwrap().push(v);
                unsafe { (api().g_idle_add)(drain as GCallback, std::ptr::null_mut()) };
            }
        }
        // the app is gone: save, then end (or end anyway after a moment)
        unsafe { (api().g_idle_add)(jar::save_and_exit as GCallback, std::ptr::null_mut()) };
        std::thread::sleep(std::time::Duration::from_secs(3));
        std::process::exit(0);
    });
    loop {
        unsafe { (a.g_main_context_iteration)(std::ptr::null_mut(), 1) };
    }
}
