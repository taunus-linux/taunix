//! A one-window Wayland compositor that lives inside a Slint app.
//!
//! The web engine (taunus-webview: GTK4 + WebKitGTK) connects to it as a normal Wayland client. Its
//! window is "fullscreen" at the size of the Slint element; every commit is composed (toplevel,
//! subsurfaces, popups such as <select> lists) into one RGBA picture that goes to Slint. Touch,
//! pointer and keys come back the other way, and text-input-v3 tells when a text field on the page
//! has focus (so the host can raise the on-screen keyboard). Buffers are wl_shm only: the engine
//! draws in software into shared memory (no GPU buffer sharing yet).
mod dump;
mod handlers;
mod input;
mod picture;
mod server;
mod shell;
mod state;
mod surface;
mod text_input;

pub use server::spawn;
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// From the host (Slint side) to the compositor thread.
pub enum Cmd {
    Resize(i32, i32),
    /// touch-style press/move/release (scrolls and taps like a finger)
    Touch(Phase, f64, f64),
    /// pointer move without a press (hover)
    Hover(f64, f64),
    /// a mouse button other than the left one (code: BTN_RIGHT 0x111, BTN_MIDDLE 0x112)
    Button(u32, bool, f64, f64),
    Scroll(f64, f64, f64, f64),
    /// evdev key code, pressed
    Key(u32, bool),
    /// text for the field that has focus (commit_string), or typed key by key if no field asked for
    /// text
    Text(String),
    /// the last picture is on screen: the client may draw the next one
    Shown,
    /// the page is gone (the channel stays open: the frame callback holds a sender for `Shown`)
    Quit,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// From the compositor thread to the host.
pub enum Out {
    Frame(SharedPixelBuffer<Rgba8Pixel>),
    /// a text field has focus (true) or lost it
    Editing(bool),
}
