//! Text commands of the control stream, one per line.
//!
//! ```text
//! m X Y        pointer to X, Y (fractions 0..1 of the screen)
//! r DX DY      pointer moves by DX, DY pixels (a mouse, no window to take positions from)
//! b CODE 1|0   button (Linux code: 272 left, 273 right, 274 middle) down / up
//! a V H        scroll by V / H wheel steps (positive = down / right)
//! k CODE 1|0   key (Linux evdev code) down / up
//! layout L [V] keyboard layout of the sender (xkb names, e.g. `de` or `us intl`)
//! frame        send the next screen image
//! ```
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Move(f64, f64),
    Rel(f64, f64),
    Button(u32, bool),
    Axis(f64, f64),
    Key(u32, bool),
    Layout(String, String),
    Frame,
}

fn num(s: Option<&str>) -> Result<f64, String> {
    s.and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| "number expected".to_string())
}

fn code(s: Option<&str>) -> Result<u32, String> {
    s.and_then(|v| v.parse().ok()).ok_or_else(|| "key/button code expected".to_string())
}

fn down(s: Option<&str>) -> Result<bool, String> {
    match s {
        Some("1") => Ok(true),
        Some("0") => Ok(false),
        _ => Err("1 or 0 expected".into()),
    }
}

/// Layout and variant end up inside an xkb include string: letters, digits, `_`, `-` only.
fn xkb_name(s: &str) -> Result<String, String> {
    if s.len() <= 32
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ',')
    {
        Ok(s.to_string())
    } else {
        Err(format!("bad layout name `{s}`"))
    }
}

pub fn parse(line: &str) -> Result<Command, String> {
    let mut w = line.split_whitespace();
    let c = match w.next() {
        Some("m") => Command::Move(num(w.next())?.clamp(0.0, 1.0), num(w.next())?.clamp(0.0, 1.0)),
        Some("r") => Command::Rel(num(w.next())?, num(w.next())?),
        Some("b") => Command::Button(code(w.next())?, down(w.next())?),
        Some("a") => Command::Axis(num(w.next())?, num(w.next())?),
        Some("k") => Command::Key(code(w.next())?, down(w.next())?),
        Some("layout") => Command::Layout(
            xkb_name(w.next().ok_or("layout expected")?)?,
            xkb_name(w.next().unwrap_or(""))?,
        ),
        Some("frame") => Command::Frame,
        Some(other) => return Err(format!("unknown command `{other}`")),
        None => return Err("empty line".into()),
    };
    Ok(c)
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = |b: &bool| if *b { 1 } else { 0 };
        match self {
            Command::Move(x, y) => write!(f, "m {x:.5} {y:.5}"),
            Command::Rel(x, y) => write!(f, "r {x} {y}"),
            Command::Button(c, b) => write!(f, "b {c} {}", d(b)),
            Command::Axis(v, h) => write!(f, "a {v} {h}"),
            Command::Key(c, b) => write!(f, "k {c} {}", d(b)),
            Command::Layout(l, v) => write!(f, "layout {l} {v}"),
            Command::Frame => write!(f, "frame"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for c in [
            Command::Move(0.25, 0.5),
            Command::Rel(-3.0, 12.0),
            Command::Button(272, true),
            Command::Axis(-1.0, 0.0),
            Command::Key(30, false),
            Command::Layout("de".into(), "nodeadkeys".into()),
            Command::Frame,
        ] {
            assert_eq!(parse(&c.to_string()).unwrap(), c);
        }
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("").is_err() && parse("zap").is_err() && parse("m 1").is_err());
        assert!(parse("k 30 2").is_err() && parse("m nan 0").is_err());
        assert!(parse("layout de\"; evil").is_err());
    }

    #[test]
    fn move_is_clamped() {
        assert_eq!(parse("m 3 -1").unwrap(), Command::Move(1.0, 0.0));
    }
}
