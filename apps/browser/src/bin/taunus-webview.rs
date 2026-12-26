//! taunus-webview: the web engine process of taunus-browser.
//!
//! One GTK4 window holding a WebKitWebView, drawn into the nested compositor of the Slint app that started it
//! (WAYLAND_DISPLAY points there). GTK and WebKit are loaded at runtime (no build-time dependency).
//! Commands come as JSON lines on stdin, page state goes out as JSON lines on stdout:
//!   in:  {"load":url} {"back":1} {"forward":1} {"reload":1} {"stop":1} {"zoom":1.25}
//!   out: {"url":..} {"title":..} {"progress":0.4} {"loading":true} {"history":[back,forward]} {"crashed":reason}
//!        {"error":text}
//! The process ends when stdin closes (the app went away).
//!
//! Saved logins: the web session lives in memory only (WebKit writes nothing to disk); cookies are kept in
//! $XDG_DATA_HOME/taunus-browser/cookies.enc, encrypted (ChaCha20-Poly1305) with a key from taunus-keyd, which hands
//! it only to this program, untraced, non-dumpable and running only root's code. So the user's other programs can
//! neither read the file, nor get the key, nor read this process (or, with the WebKit helpers installed 0711, the
//! WebKit processes).
#[path = "../engine_env.rs"]
mod engine_env;
taunus_i18n::load!();
use libloading::Library;
use std::ffi::{c_char, c_double, c_int, c_uint, c_ulong, c_void, CStr, CString};
use std::io::{BufRead, Write};
use std::sync::{Mutex, OnceLock};

type P = *mut c_void;
type GCallback = *const c_void;

#[path = "../webview_chooser.rs"]
mod chooser;

macro_rules! api {
    ($($lib:ident { $($name:ident: fn($($a:ty),*) $(-> $r:ty)?;)* })*) => {
        #[allow(non_snake_case)]
        struct Api { $($($name: unsafe extern "C" fn($($a),*) $(-> $r)?,)*)* }
        fn load() -> Result<Api, String> {
            $(let $lib = open(stringify!($lib))?;)*
            unsafe {
                Ok(Api { $($($name: *$lib.get(concat!(stringify!($name), "\0").as_bytes()).map_err(|e| format!("{}: {e}", stringify!($name)))?,)*)* })
            }
        }
    };
}

fn open(which: &str) -> Result<&'static Library, String> {
    let names: &[&str] = match which {
        "glib" => &["libglib-2.0.so.0"],
        "gobject" => &["libgobject-2.0.so.0"],
        "gtk" => &["libgtk-4.so.1"],
        "soup" => &["libsoup-3.0.so.0"],
        _ => &["libwebkitgtk-6.0.so.4"],
    };
    for n in names {
        if let Ok(l) = unsafe { Library::new(n) } {
            return Ok(Box::leak(Box::new(l)));
        }
    }
    Err(format!("{} not found (is webkit2gtk-6.0 installed?)", names[0]))
}

api! {
    glib {
        g_idle_add: fn(GCallback, P) -> c_uint;
        g_main_context_iteration: fn(P, c_int) -> c_int;
        g_timeout_add: fn(c_uint, GCallback, P) -> c_uint;
        g_date_time_new_from_unix_utc: fn(i64) -> P;
        g_date_time_to_unix: fn(P) -> i64;
        g_date_time_unref: fn(P);
        g_list_free: fn(P);
    }
    soup {
        soup_cookie_new: fn(*const c_char, *const c_char, *const c_char, *const c_char, c_int) -> P;
        soup_cookie_free: fn(P);
        soup_cookie_get_name: fn(P) -> *const c_char;
        soup_cookie_get_value: fn(P) -> *const c_char;
        soup_cookie_get_domain: fn(P) -> *const c_char;
        soup_cookie_get_path: fn(P) -> *const c_char;
        soup_cookie_get_expires: fn(P) -> P;
        soup_cookie_set_expires: fn(P, P);
        soup_cookie_get_secure: fn(P) -> c_int;
        soup_cookie_set_secure: fn(P, c_int);
        soup_cookie_get_http_only: fn(P) -> c_int;
        soup_cookie_set_http_only: fn(P, c_int);
        soup_cookie_get_same_site_policy: fn(P) -> c_int;
        soup_cookie_set_same_site_policy: fn(P, c_int);
    }
    gobject {
        g_object_ref: fn(P) -> P;
        g_object_unref: fn(P);
        g_signal_connect_data: fn(P, *const c_char, GCallback, P, P, c_int) -> c_ulong;
        g_object_new_with_properties: fn(usize, c_uint, *const *const c_char, *const GValue) -> P;
        g_value_init: fn(*mut GValue, usize) -> *mut GValue;
        g_value_set_object: fn(*mut GValue, P);
        g_value_unset: fn(*mut GValue);
    }
    gtk {
        gtk_init_check: fn() -> c_int;
        gtk_window_new: fn() -> P;
        gtk_window_set_child: fn(P, P);
        gtk_window_set_decorated: fn(P, c_int);
        gtk_window_present: fn(P);
        gtk_window_fullscreen: fn(P);
    }
    webkit {
        webkit_web_view_get_type: fn() -> usize;
        webkit_network_session_new_ephemeral: fn() -> P;
        webkit_web_view_load_uri: fn(P, *const c_char);
        webkit_web_view_get_uri: fn(P) -> *const c_char;
        webkit_web_view_get_title: fn(P) -> *const c_char;
        webkit_web_view_get_estimated_load_progress: fn(P) -> c_double;
        webkit_web_view_is_loading: fn(P) -> c_int;
        webkit_web_view_can_go_back: fn(P) -> c_int;
        webkit_web_view_can_go_forward: fn(P) -> c_int;
        webkit_web_view_go_back: fn(P);
        webkit_web_view_go_forward: fn(P);
        webkit_web_view_reload: fn(P);
        webkit_web_view_stop_loading: fn(P);
        webkit_web_view_set_zoom_level: fn(P, c_double);
        webkit_web_view_get_settings: fn(P) -> P;
        webkit_settings_set_hardware_acceleration_policy: fn(P, c_int);
        webkit_settings_set_enable_smooth_scrolling: fn(P, c_int);
        webkit_navigation_action_get_request: fn(P) -> P;
        webkit_file_chooser_request_get_select_multiple: fn(P) -> c_int;
        webkit_file_chooser_request_select_files: fn(P, *const *const c_char);
        webkit_file_chooser_request_cancel: fn(P);
        webkit_uri_request_get_uri: fn(P) -> *const c_char;
        webkit_network_session_get_cookie_manager: fn(P) -> P;
        webkit_cookie_manager_add_cookie: fn(P, P, P, GCallback, P);
        webkit_cookie_manager_add_cookie_finish: fn(P, P, P) -> c_int;
        webkit_cookie_manager_get_all_cookies: fn(P, P, GCallback, P);
        webkit_cookie_manager_get_all_cookies_finish: fn(P, P, P) -> P;
    }
}

/// GValue: a GType and two 8-byte data words
#[repr(C)]
struct GValue {
    g_type: usize,
    data: [u64; 2],
}

#[repr(C)]
struct GList {
    data: P,
    next: *mut GList,
    prev: *mut GList,
}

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

unsafe extern "C" fn on_uri(_: P, _: P, _: P) {
    emit(serde_json::json!({ "url": text((api().webkit_web_view_get_uri)(view())) }));
    history();
}

unsafe extern "C" fn on_title(_: P, _: P, _: P) {
    emit(serde_json::json!({ "title": text((api().webkit_web_view_get_title)(view())) }));
}

unsafe extern "C" fn on_progress(_: P, _: P, _: P) {
    emit(
        serde_json::json!({ "progress": (api().webkit_web_view_get_estimated_load_progress)(view()) }),
    );
}

unsafe extern "C" fn on_loading(_: P, _: P, _: P) {
    emit(serde_json::json!({ "loading": (api().webkit_web_view_is_loading)(view()) != 0 }));
    history();
}

unsafe extern "C" fn on_load_changed(_: P, _: c_int, _: P) {
    history();
}

fn history() {
    let a = api();
    unsafe {
        emit(
            serde_json::json!({ "history": [(a.webkit_web_view_can_go_back)(view()) != 0, (a.webkit_web_view_can_go_forward)(view()) != 0] }),
        )
    };
}

/// target=_blank and window.open: one page at a time, so the link opens here, if it is a web page (a page must not
/// run javascript: in the top frame or open file: or data: this way)
unsafe extern "C" fn on_create(_: P, action: P, _: P) -> P {
    let a = api();
    let req = (a.webkit_navigation_action_get_request)(action);
    if !req.is_null() {
        let uri = (a.webkit_uri_request_get_uri)(req);
        if !uri.is_null() {
            let u = CStr::from_ptr(uri).to_string_lossy().into_owned();
            if web_page(&u) {
                load_uri(&u);
            }
        }
    }
    std::ptr::null_mut()
}

fn web_page(u: &str) -> bool {
    let scheme = u.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
    matches!(scheme.as_str(), "http" | "https")
}

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *const c_char,
}

unsafe extern "C" fn on_load_failed(
    _: P,
    _: c_int,
    uri: *const c_char,
    err: *const GError,
    _: P,
) -> c_int {
    let msg = if err.is_null() { String::new() } else { text((*err).message) };
    emit(serde_json::json!({ "error": msg, "failing": text(uri) }));
    0 // WebKit shows its own error page
}

unsafe extern "C" fn on_crashed(v: P, reason: c_int, _: P) {
    emit(serde_json::json!({ "crashed": reason }));
    (api().webkit_web_view_reload)(v);
}

/// Runs on the GTK thread: the commands that came in on stdin.
unsafe extern "C" fn drain(_: P) -> c_int {
    let msgs: Vec<serde_json::Value> = std::mem::take(&mut *INBOX.lock().unwrap());
    let (a, v) = (api(), view());
    if !jar::ready() {
        // the saved logins go in first; the commands wait for them
        INBOX.lock().unwrap().splice(0..0, msgs);
        return 0;
    }
    for m in msgs {
        if let Some(u) = m["load"].as_str() {
            load_uri(u);
        } else if m.get("back").is_some() {
            (a.webkit_web_view_go_back)(v);
        } else if m.get("forward").is_some() {
            (a.webkit_web_view_go_forward)(v);
        } else if m.get("reload").is_some() {
            (a.webkit_web_view_reload)(v);
        } else if m.get("stop").is_some() {
            (a.webkit_web_view_stop_loading)(v);
        } else if let Some(z) = m["zoom"].as_f64() {
            (a.webkit_web_view_set_zoom_level)(v, z);
        } else if let Some(files) = m["chosen"].as_array() {
            chooser::answer(files);
        }
    }
    0 // G_SOURCE_REMOVE
}

/// Web pages only: no javascript: (would run in the open page) or file: addresses.
fn load_uri(u: &str) {
    let scheme = u.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
    if !matches!(scheme.as_str(), "http" | "https" | "about" | "data") {
        emit(serde_json::json!({ "error": format!("{scheme}: addresses are not opened") }));
        return;
    }
    if let Ok(c) = CString::new(u) {
        unsafe { (api().webkit_web_view_load_uri)(view(), c.as_ptr()) };
    }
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
        // nothing on disk in the clear: the session lives in memory, the cookies are saved encrypted (jar)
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
            (a.webkit_settings_set_hardware_acceleration_policy)(s, 1); // WEBKIT_HARDWARE_ACCELERATION_POLICY_NEVER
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

/// The cookie jar: the saved logins, encrypted on disk, loaded into the session at start.
mod jar {
    use super::*;
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305, NONCE_LEN};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const MAGIC: &[u8; 4] = b"TXC1";
    const KEYD: &str = "/run/taunus-keyd.sock";

    static KEY: OnceLock<Option<LessSafeKey>> = OnceLock::new();
    static CM: OnceLock<usize> = OnceLock::new();
    static PENDING: AtomicUsize = AtomicUsize::new(0);
    static READY: AtomicBool = AtomicBool::new(false);
    static SCHEDULED: AtomicBool = AtomicBool::new(false);
    static EXITING: AtomicBool = AtomicBool::new(false);

    pub fn ready() -> bool {
        READY.load(Ordering::SeqCst)
    }

    fn dir() -> PathBuf {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".local/share"))
            })
            .unwrap_or_else(|| "/tmp".into())
            .join("taunus-browser")
    }

    /// From taunus-keyd; tests hand one in on a file descriptor instead (TAUNUS_WEBVIEW_KEY_FD).
    pub fn fetch_key() -> Option<[u8; 32]> {
        use std::io::Read;
        // a private view (a program's sign-in page) neither reads nor saves the browser's logins
        if std::env::var_os("TAUNUS_WEBVIEW_PRIVATE").is_some() {
            return None;
        }
        let mut k = [0u8; 32];
        if let Some(fd) =
            std::env::var("TAUNUS_WEBVIEW_KEY_FD").ok().and_then(|f| f.parse::<i32>().ok())
        {
            use std::os::fd::FromRawFd;
            let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
            return f.read_exact(&mut k).ok().map(|_| k);
        }
        let got = (|| -> std::io::Result<()> {
            let mut s = std::os::unix::net::UnixStream::connect(KEYD)?;
            s.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
            // the service checks who connected, then says ready; only then the request
            let mut hello = [0u8; 6];
            s.read_exact(&mut hello)?;
            if &hello != b"ready\n" {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            s.write_all(b"browser\n")?;
            s.read_exact(&mut k)
        })();
        match got {
            Ok(()) => Some(k),
            Err(e) => {
                eprintln!("taunus-webview: no key from taunus-keyd ({e}): logins are not saved");
                None
            }
        }
    }

    fn cipher() -> Option<&'static LessSafeKey> {
        KEY.get().and_then(|k| k.as_ref())
    }

    pub fn seal(key: &LessSafeKey, plain: &[u8]) -> Vec<u8> {
        let mut n = [0u8; NONCE_LEN];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut n).expect("random");
        let mut buf = plain.to_vec();
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(n), Aad::from(MAGIC), &mut buf)
            .expect("seal");
        [MAGIC.as_slice(), &n, &buf].concat()
    }

    pub fn unseal(key: &LessSafeKey, data: &[u8]) -> Option<Vec<u8>> {
        if data.len() < 4 + NONCE_LEN || &data[..4] != MAGIC {
            return None;
        }
        let n: [u8; NONCE_LEN] = data[4..4 + NONCE_LEN].try_into().ok()?;
        let mut buf = data[4 + NONCE_LEN..].to_vec();
        let plain =
            key.open_in_place(Nonce::assume_unique_for_key(n), Aad::from(MAGIC), &mut buf).ok()?;
        Some(plain.to_vec())
    }

    /// Puts the saved cookies into the session, then lets the page load.
    pub unsafe fn open(key: Option<[u8; 32]>, cm: P) {
        let _ = CM.set(cm as usize);
        let key = key.map(|k| LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &k).unwrap()));
        let _ = KEY.set(key);
        let d = dir();
        // the old plaintext store of earlier versions
        for f in ["cookies.sqlite", "cookies.sqlite-wal", "cookies.sqlite-shm"] {
            let _ = std::fs::remove_file(d.join(f));
        }
        let saved = cipher().and_then(|k| {
            let data = std::fs::read(d.join("cookies.enc")).ok()?;
            let plain = unseal(k, &data);
            if plain.is_none() {
                eprintln!("taunus-webview: the saved logins do not open with this key");
            }
            serde_json::from_slice::<Vec<serde_json::Value>>(&plain?).ok()
        });
        let a = api();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        PENDING.store(1, Ordering::SeqCst);
        for c in saved.unwrap_or_default() {
            let s = |k: &str| CString::new(c[k].as_str().unwrap_or("")).unwrap_or_default();
            let exp = c["e"].as_i64();
            if exp.is_some_and(|e| e <= now) {
                continue;
            }
            let ck = (a.soup_cookie_new)(
                s("n").as_ptr(),
                s("v").as_ptr(),
                s("d").as_ptr(),
                s("p").as_ptr(),
                -1,
            );
            if ck.is_null() {
                continue;
            }
            if let Some(e) = exp {
                let dt = (a.g_date_time_new_from_unix_utc)(e);
                (a.soup_cookie_set_expires)(ck, dt);
                (a.g_date_time_unref)(dt);
            }
            (a.soup_cookie_set_secure)(ck, c["s"].as_bool().unwrap_or(false) as c_int);
            (a.soup_cookie_set_http_only)(ck, c["h"].as_bool().unwrap_or(false) as c_int);
            (a.soup_cookie_set_same_site_policy)(ck, c["ss"].as_i64().unwrap_or(0) as c_int);
            PENDING.fetch_add(1, Ordering::SeqCst);
            (a.webkit_cookie_manager_add_cookie)(
                cm,
                ck,
                std::ptr::null_mut(),
                added as GCallback,
                std::ptr::null_mut(),
            );
            (a.soup_cookie_free)(ck);
        }
        done_one();
    }

    unsafe extern "C" fn added(cm: P, res: P, _: P) {
        (api().webkit_cookie_manager_add_cookie_finish)(cm, res, std::ptr::null_mut());
        done_one();
    }

    unsafe fn done_one() {
        if PENDING.fetch_sub(1, Ordering::SeqCst) == 1 {
            READY.store(true, Ordering::SeqCst);
            if cipher().is_some() {
                connect(*CM.get().unwrap() as P, "changed", changed as GCallback);
            }
            (api().g_idle_add)(drain as GCallback, std::ptr::null_mut());
        }
    }

    unsafe extern "C" fn changed(_: P, _: P) {
        if !SCHEDULED.swap(true, Ordering::SeqCst) {
            (api().g_timeout_add)(1000, tick as GCallback, std::ptr::null_mut());
        }
    }

    unsafe extern "C" fn tick(_: P) -> c_int {
        SCHEDULED.store(false, Ordering::SeqCst);
        save();
        0
    }

    unsafe fn save() {
        if !ready() || cipher().is_none() {
            if EXITING.load(Ordering::SeqCst) {
                std::process::exit(0);
            }
            return;
        }
        let cm = *CM.get().unwrap() as P;
        (api().webkit_cookie_manager_get_all_cookies)(
            cm,
            std::ptr::null_mut(),
            got_all as GCallback,
            std::ptr::null_mut(),
        );
    }

    pub unsafe extern "C" fn save_and_exit(_: P) -> c_int {
        EXITING.store(true, Ordering::SeqCst);
        save();
        0
    }

    unsafe extern "C" fn got_all(cm: P, res: P, _: P) {
        let a = api();
        let list = (a.webkit_cookie_manager_get_all_cookies_finish)(cm, res, std::ptr::null_mut())
            as *mut GList;
        let mut out = Vec::new();
        let mut l = list;
        while !l.is_null() {
            let c = (*l).data;
            let exp = (a.soup_cookie_get_expires)(c);
            out.push(serde_json::json!({
                "n": text((a.soup_cookie_get_name)(c)),
                "v": text((a.soup_cookie_get_value)(c)),
                "d": text((a.soup_cookie_get_domain)(c)),
                "p": text((a.soup_cookie_get_path)(c)),
                "e": if exp.is_null() { serde_json::Value::Null } else { (a.g_date_time_to_unix)(exp).into() },
                "s": (a.soup_cookie_get_secure)(c) != 0,
                "h": (a.soup_cookie_get_http_only)(c) != 0,
                "ss": (a.soup_cookie_get_same_site_policy)(c),
            }));
            (a.soup_cookie_free)(c);
            l = (*l).next;
        }
        if !list.is_null() {
            (a.g_list_free)(list as P);
        }
        if let Some(k) = cipher() {
            let plain = serde_json::to_vec(&out).unwrap_or_default();
            let d = dir();
            let _ = std::fs::create_dir_all(&d);
            let _ =
                std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700));
            if let Err(e) = taunus_core::paths::write_atomic(
                &d.join("cookies.enc"),
                &seal(k, &plain),
                Some(0o600),
            ) {
                eprintln!("taunus-webview: saving the logins: {e}");
            }
        }
        if EXITING.load(Ordering::SeqCst) {
            std::process::exit(0);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn sealed_opens_only_with_its_key() {
            let k =
                |b: u8| LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &[b; 32]).unwrap());
            let s = seal(&k(1), b"sid=secret");
            assert!(!s.windows(6).any(|w| w == b"secret"));
            assert_eq!(unseal(&k(1), &s).unwrap(), b"sid=secret");
            assert!(unseal(&k(2), &s).is_none());
            let mut t = s.clone();
            *t.last_mut().unwrap() ^= 1;
            assert!(unseal(&k(1), &t).is_none());
        }
    }
}
