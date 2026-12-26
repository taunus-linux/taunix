//! GLib, GTK, libsoup and WebKit, loaded at runtime: the functions and structs used.
use libloading::Library;
use std::ffi::{c_char, c_double, c_int, c_uint, c_ulong, c_void};

pub type P = *mut c_void;
pub type GCallback = *const c_void;

macro_rules! api {
    ($($lib:ident { $($name:ident: fn($($a:ty),*) $(-> $r:ty)?;)* })*) => {
        #[allow(non_snake_case)]
        pub struct Api { $($(pub $name: unsafe extern "C" fn($($a),*) $(-> $r)?,)*)* }
        pub fn load() -> Result<Api, String> {
            $(let $lib = open(stringify!($lib))?;)*
            unsafe {
                Ok(Api { $($($name: *$lib
                    .get(concat!(stringify!($name), "\0").as_bytes())
                    .map_err(|e| format!("{}: {e}", stringify!($name)))?,)*)* })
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
pub struct GValue {
    pub g_type: usize,
    pub data: [u64; 2],
}

#[repr(C)]
pub struct GList {
    pub data: P,
    pub next: *mut GList,
    pub prev: *mut GList,
}

#[repr(C)]
pub struct GError {
    pub domain: u32,
    pub code: c_int,
    pub message: *const c_char,
}
