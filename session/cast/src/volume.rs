//! One volume while a phone plays here: the speaker's level and the phone's slider (AVRCP absolute
//! volume, 0..127) are kept equal. The device's level wins when a phone connects (nothing gets
//! louder by connecting); after that whichever side moves is copied to the other. PipeWire leaves
//! the phone's volume alone (wireplumber, `bluez5.hw-volume`), so the speaker is the only place the
//! sound gets quieter.

/// What to change.
#[derive(Debug, PartialEq)]
pub enum Act {
    /// the phone's slider (MediaTransport1.Volume)
    Phone(u16),
    /// the speaker (0..1, wpctl's scale), the phone moved
    Speaker(f32),
}

/// Speaker levels closer than this are the same (wpctl reads two decimals; one phone step is
/// 1/127).
const SAME: f32 = 0.006;
/// A phone answers our write with its own nearest step (Android has 15–30 of them): that close and
/// that soon, it is the echo, not the user.
const ECHO: u16 = 6;
const ECHO_TIME: std::time::Duration = std::time::Duration::from_secs(2);

pub fn to_phone(speaker: f32) -> u16 {
    (speaker.clamp(0.0, 1.0) * 127.0).round() as u16
}

pub fn to_speaker(phone: u16) -> f32 {
    phone.min(127) as f32 / 127.0
}

#[derive(Default)]
pub struct Sync {
    transport: Option<String>,
    /// what the phone's slider is at, as far as we know (None: not told yet, or our write failed)
    phone: Option<u16>,
    /// the speaker level both sides agree on
    speaker: f32,
    /// the device's level has reached the phone once
    synced: bool,
    /// our last write to the phone, until it answers
    echo: Option<(u16, std::time::Instant)>,
}

impl Sync {
    /// A new snapshot of the transport: its path (None: no phone) and the phone's slider (None
    /// until it has one).
    pub fn transport(
        &mut self,
        path: Option<&str>,
        phone: Option<u16>,
        speaker: impl FnOnce() -> f32,
    ) -> Option<Act> {
        let Some(path) = path else {
            *self = Sync::default();
            return None;
        };
        if self.transport.as_deref() != Some(path) {
            *self = Sync { transport: Some(path.into()), ..Default::default() };
            self.speaker = speaker();
        }
        let phone = phone?;
        if !self.synced {
            // connected: the phone gets the device's level
            let t = to_phone(self.speaker);
            self.phone = Some(t);
            return (phone != t).then_some(Act::Phone(t));
        }
        if self.phone == Some(phone) {
            return None;
        }
        if let Some((t, at)) = self.echo.take() {
            if phone.abs_diff(t) <= ECHO && at.elapsed() < ECHO_TIME {
                self.phone = Some(phone);
                return None;
            }
        }
        self.phone = Some(phone);
        self.speaker = to_speaker(phone);
        Some(Act::Speaker(self.speaker))
    }

    /// The phone took the level we wrote (or already had it).
    pub fn written(&mut self, ok: bool) {
        if ok {
            self.synced = true;
            self.echo = self.phone.map(|t| (t, std::time::Instant::now()));
        } else {
            self.phone = None;
        }
    }

    /// The speaker's level now (polled): moved here → the phone follows.
    pub fn speaker(&mut self, now: f32) -> Option<Act> {
        self.transport.as_ref()?;
        if (now - self.speaker).abs() < SAME {
            return None;
        }
        self.speaker = now;
        let t = to_phone(now);
        if !self.synced || self.phone == Some(t) {
            return None;
        }
        self.phone = Some(t);
        Some(Act::Phone(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_level_wins_when_a_phone_connects() {
        let mut s = Sync::default();
        assert_eq!(s.transport(Some("/t"), None, || 0.3), None, "no slider yet: wait for it");
        assert_eq!(s.transport(Some("/t"), Some(127), || unreachable!()), Some(Act::Phone(38)));
        s.written(true);
        assert_eq!(s.transport(Some("/t"), Some(38), || 0.0), None, "our own write comes back");
    }

    #[test]
    fn the_phone_moves_the_speaker() {
        let mut s = Sync::default();
        s.transport(Some("/t"), Some(38), || 0.3);
        s.written(true);
        assert_eq!(s.transport(Some("/t"), Some(64), || 0.0), Some(Act::Speaker(64.0 / 127.0)));
        assert_eq!(s.speaker(0.50), None, "the speaker reads back what we set (two decimals)");
    }

    #[test]
    fn the_speaker_moves_the_phone() {
        let mut s = Sync::default();
        s.transport(Some("/t"), Some(38), || 0.3);
        s.written(true);
        assert_eq!(s.speaker(0.3), None);
        assert_eq!(s.speaker(0.56), Some(Act::Phone(71)));
        assert_eq!(s.transport(Some("/t"), Some(71), || 0.0), None, "the echo of our write");
        assert_eq!(s.speaker(0.0), Some(Act::Phone(0)), "muted");
    }

    #[test]
    fn the_phone_rounding_our_write_is_no_change() {
        let mut s = Sync::default();
        s.transport(Some("/t"), Some(38), || 0.3);
        s.written(true);
        assert_eq!(s.speaker(0.56), Some(Act::Phone(71)));
        s.written(true);
        assert_eq!(s.transport(Some("/t"), Some(68), || 0.0), None, "its nearest step");
        assert_eq!(s.speaker(0.56), None, "the speaker stays where it was put");
        assert_eq!(
            s.transport(Some("/t"), Some(60), || 0.0),
            Some(Act::Speaker(60.0 / 127.0)),
            "then the user again"
        );
    }

    #[test]
    fn a_failed_write_is_tried_again() {
        let mut s = Sync::default();
        assert_eq!(s.transport(Some("/t"), Some(100), || 0.5), Some(Act::Phone(64)));
        s.written(false);
        assert_eq!(s.transport(Some("/t"), Some(100), || 0.0), Some(Act::Phone(64)));
        assert_eq!(s.speaker(0.8), None, "not synced: the speaker does not write either");
    }

    #[test]
    fn a_new_phone_starts_over() {
        let mut s = Sync::default();
        s.transport(Some("/a"), Some(64), || 0.5);
        s.written(true);
        assert_eq!(s.transport(None, None, || 0.0), None);
        assert_eq!(s.speaker(0.9), None, "no phone");
        assert_eq!(s.transport(Some("/b"), Some(10), || 0.2), Some(Act::Phone(25)));
    }
}
