//! Where the on-screen keyboard is, for the apps: the shell publishes the keyboard's (target)
//! rectangle in a small file in the runtime dir and every app's text fields move out of its way
//! (see `TextField` in the theme). Screen pixels; no file or a zero rectangle = no keyboard.
use crate::paths::{runtime_dir, write_atomic};
use std::cell::Cell;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn path() -> PathBuf {
    runtime_dir().join("taunus-kbd")
}

fn encode(r: Option<Rect>) -> String {
    let r = r.filter(|r| r.w > 0.0 && r.h > 0.0).unwrap_or_default();
    format!("{:.0} {:.0} {:.0} {:.0}\n", r.x, r.y, r.w, r.h)
}

fn decode(s: &str) -> Option<Rect> {
    let v: Vec<f32> = s.split_whitespace().map(|t| t.parse().ok()).collect::<Option<_>>()?;
    let [x, y, w, h] = v[..] else { return None };
    (w > 0.0 && h > 0.0).then_some(Rect { x, y, w, h })
}

thread_local! {
    static LAST: Cell<Option<Option<[i32; 4]>>> = const { Cell::new(None) };
}

/// Shell side: say where the keyboard is (or None when it is hidden). Writes only when it changed.
pub fn publish(r: Option<Rect>) {
    let r = r.filter(|r| r.w > 0.0 && r.h > 0.0);
    let key = r.map(|r| [r.x as i32, r.y as i32, r.w as i32, r.h as i32]);
    if LAST.with(|l| l.replace(Some(key))) == Some(key) {
        return;
    }
    if let Err(e) = write_atomic(&path(), encode(r).as_bytes(), Some(0o644)) {
        eprintln!("taunus: keyboard position: {e}");
    }
}

/// App side: the keyboard now, if there is one.
pub fn current() -> Option<Rect> {
    decode(&std::fs::read_to_string(path()).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_none() {
        let r = Rect { x: 0.0, y: 470.0, w: 1280.0, h: 330.0 };
        assert_eq!(decode(&encode(Some(r))), Some(r));
        assert_eq!(decode(&encode(None)), None);
        assert_eq!(decode("garbage"), None);
        assert_eq!(decode("1 2 3"), None);
    }
}
