//! The connection to the device: send input lines, receive screen frames.
use super::canvas::Image;
use crate::control::{client::Sender, command::Command};
use crate::proto::{read_frame, Kind};
use std::net::TcpStream;
use zune_core::bytestream::ZCursor;
use zune_jpeg::JpegDecoder;

/// What the receiver thread tells the window.
pub enum Event {
    Frame(Image),
    /// the device ended the session (message for the terminal)
    Closed(String),
}

pub fn decode(jpeg: &[u8]) -> Result<Image, String> {
    let mut d = JpegDecoder::new(ZCursor::new(jpeg));
    let rgb = d.decode().map_err(|e| format!("bad frame: {e:?}"))?;
    let (width, height) = d.dimensions().ok_or("bad frame: no size")?;
    if rgb.len() < width * height * 3 {
        return Err("bad frame: short".into());
    }
    let pixels = rgb
        .chunks_exact(3)
        .take(width * height)
        .map(|p| (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32)
        .collect();
    Ok(Image { width, height, pixels })
}

/// Receive loop: every decoded frame goes to `deliver`, then the next one is requested.
pub fn receive(mut stream: TcpStream, tx: &Sender, deliver: impl Fn(Event)) {
    loop {
        match read_frame(&mut stream) {
            Ok((Kind::Data, jpeg)) => match decode(&jpeg) {
                Ok(img) => {
                    deliver(Event::Frame(img));
                    if tx.send(&Command::Frame).is_err() {
                        return deliver(Event::Closed("connection lost".into()));
                    }
                }
                Err(e) => return deliver(Event::Closed(e)),
            },
            Ok((Kind::Err, msg)) => eprint!("tdt: device: {}", String::from_utf8_lossy(&msg)),
            Ok((Kind::Exit, _)) => {
                return deliver(Event::Closed("device ended the session".into()))
            }
            Ok(_) => {}
            Err(_) => return deliver(Event::Closed("connection lost".into())),
        }
    }
}
