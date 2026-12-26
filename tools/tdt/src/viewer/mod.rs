//! `tdt control`: a window with the device's screen; mouse and keyboard in it control the device.
//!
//! - [`link`]: the connection (input out, JPEG frames in)
//! - [`canvas`]: image fitting, drawing, window -> screen coordinates
//! - [`keys`]: evdev key codes
//! - [`app`]: the winit window that ties them together
mod app;
mod canvas;
mod keys;
mod link;

use crate::control::command::Command;
use std::net::TcpStream;
use std::thread;
use winit::event_loop::EventLoop;

/// Run the control session on an authenticated connection until the window closes.
pub fn run(stream: TcpStream, layout: Option<&str>) -> Result<(), String> {
    let tx = crate::control::client::Sender::new(stream.try_clone().map_err(|e| e.to_string())?);
    let (l, v) = crate::control::layout::host_layout(layout);
    tx.start()
        .and_then(|_| tx.send(&Command::Layout(l, v)))
        .and_then(|_| tx.send(&Command::Frame))
        .map_err(|e| e.to_string())?;

    let el = EventLoop::<link::Event>::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = el.create_proxy();
    let receiver = thread::spawn({
        let tx = tx.clone();
        move || link::receive(stream, &tx, move |ev| drop(proxy.send_event(ev)))
    });

    let mut app = app::App::new(tx.clone());
    let result = el.run_app(&mut app).map_err(|e| e.to_string());
    tx.close();
    drop(receiver); // ends on its own when the device closes the connection
    result
}
