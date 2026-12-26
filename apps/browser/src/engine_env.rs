//! The environment the engine may run with (shared by the app, which starts it, and the engine, which enforces it).
//! Anything else could load foreign code into it (LD_PRELOAD, LD_LIBRARY_PATH, GTK/GIO/GStreamer module paths, ...),
//! and the engine holds the key to the saved logins.

const KEEP: &[&str] = &[
    "WAYLAND_DISPLAY",
    "GDK_BACKEND",
    "GSK_RENDERER",
    "GDK_DISABLE",
    "GTK_A11Y",
    "NO_AT_BRIDGE",
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "LANG",
    "LANGUAGE",
    "TZ",
    "XDG_RUNTIME_DIR",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_SESSION_TYPE",
    "DBUS_SESSION_BUS_ADDRESS",
    "TAUNUS_WEBVIEW_NO_GPU",
    "TAUNUS_WEBVIEW_KEY_FD",
    "TAUNUS_WEBVIEW_PRIVATE",
];

pub fn keep(name: &std::ffi::OsStr) -> bool {
    let n = name.to_string_lossy();
    KEEP.contains(&n.as_ref()) || n.starts_with("LC_")
}
