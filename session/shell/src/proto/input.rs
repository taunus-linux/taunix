//! Input for a companion phone (companion/): held keys, a virtual pointer, text at the cursor, and
//! what the input method says about the focused field. Child module of proto.rs.
use super::*;
use std::sync::atomic::{AtomicU32, Ordering};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::WEnum;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ContentHint, ContentPurpose,
};

const BTN_LEFT: u32 = 0x110;
/// Text sent to a phone is the end of the field, at most this many characters.
const MAX_FIELD_TEXT: usize = 2000;

/// The text field with the focus.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub password: bool,
    pub url: bool,
    /// what is in it, when the app tells; never for passwords
    pub text: Option<String>,
}

impl Field {
    pub(super) fn content(&mut self, hint: WEnum<ContentHint>, purpose: WEnum<ContentPurpose>) {
        let secret = ContentHint::HiddenText | ContentHint::SensitiveData;
        let hidden = matches!(hint, WEnum::Value(h) if h.intersects(secret));
        self.password = hidden
            || matches!(purpose, WEnum::Value(ContentPurpose::Password | ContentPurpose::Pin));
        self.url = matches!(purpose, WEnum::Value(ContentPurpose::Url));
    }

    /// As it may be told to a phone.
    pub(super) fn told(&self) -> Field {
        let mut f = self.clone();
        if f.password {
            f.text = None;
        }
        if let Some(t) = &f.text {
            let skip = t.chars().count().saturating_sub(MAX_FIELD_TEXT);
            f.text = Some(t.chars().skip(skip).collect());
        }
        f
    }
}

#[derive(Default)]
pub(super) struct Input {
    pub pointer: Option<ZwlrVirtualPointerV1>,
    /// `done` events of the input method so far (what its `commit` takes)
    pub serial: Arc<AtomicU32>,
}

impl Proto {
    /// One key down or up on the virtual keyboard.
    pub fn key(&self, code: u32, pressed: bool) {
        let Some(vk) = &self.vk else { return };
        vk.key(now_ms(), code, pressed as u32);
        self.flush();
    }

    /// Put text at the cursor of the focused field through the input method. False: there is none.
    pub fn commit_text(&self, text: &str) -> bool {
        let Some(im) = &self.grab.im else { return false };
        // one protocol message holds 4096 bytes
        let mut rest = text;
        while !rest.is_empty() {
            let mut n = rest.len().min(3000);
            while !rest.is_char_boundary(n) {
                n -= 1;
            }
            im.commit_string(rest[..n].to_string());
            im.commit(self.input.serial.load(Ordering::Relaxed));
            rest = &rest[n..];
        }
        self.flush();
        true
    }

    pub fn pointer_move(&self, dx: f32, dy: f32) {
        let Some(p) = &self.input.pointer else { return };
        p.motion(now_ms(), dx as f64, dy as f64);
        p.frame();
        self.flush();
    }

    pub fn pointer_click(&self) {
        let Some(p) = &self.input.pointer else { return };
        p.button(now_ms(), BTN_LEFT, ButtonState::Pressed);
        p.frame();
        p.button(now_ms(), BTN_LEFT, ButtonState::Released);
        p.frame();
        self.flush();
    }

    /// Positive dy moves down the page.
    pub fn pointer_scroll(&self, dx: f32, dy: f32) {
        let Some(p) = &self.input.pointer else { return };
        p.axis_source(AxisSource::Finger);
        for (axis, v) in [(Axis::HorizontalScroll, dx), (Axis::VerticalScroll, dy)] {
            if v != 0.0 {
                p.axis(now_ms(), axis, v as f64);
            }
        }
        p.frame();
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_not_told() {
        let mut f = Field { text: Some("hunter2".into()), ..Default::default() };
        f.content(WEnum::Value(ContentHint::None), WEnum::Value(ContentPurpose::Password));
        assert_eq!(f.told().text, None);
        f.content(WEnum::Value(ContentHint::SensitiveData), WEnum::Value(ContentPurpose::Normal));
        assert!(f.told().password && f.told().text.is_none());
        f.content(WEnum::Value(ContentHint::None), WEnum::Value(ContentPurpose::Url));
        assert_eq!(f.told().text.as_deref(), Some("hunter2"));
        assert!(f.url);
    }

    #[test]
    fn long_fields_keep_their_end() {
        let f = Field { text: Some("a".repeat(3000) + "end"), ..Default::default() };
        let t = f.told().text.unwrap();
        assert_eq!(t.chars().count(), MAX_FIELD_TEXT);
        assert!(t.ends_with("end"));
    }
}
