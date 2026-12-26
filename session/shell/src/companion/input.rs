//! A phone's input: injected as the device's own keys and pointer, or handled like the system keys.
//!
//! Input is refused while a prompt for rooted debugging or for a new computer is up, unless it
//! comes from a companion and no guest is connected (docs/COMPANION.md 1.7).
use crate::*;
use taunus_companion_ipc::Request;
use taunus_companion_proto::api::{Edit, Key, KeyAction, KeyPress, Motion, Text};
use taunus_companion_proto::Role;

/// A key held longer than this is let go (a phone that stopped sending).
const MAX_HELD: Duration = Duration::from_secs(20);
const KEY_L: u32 = 38;
const KEY_PLAYPAUSE: u32 = 164;
const CTRL: u32 = 0x04;

/// (connection, evdev code, since)
#[derive(Default)]
pub struct Held(Vec<(u64, u32, Instant)>);

/// Whether a phone's input is taken now.
pub fn allowed(role: Role, protected_prompt: bool, guest_connected: bool) -> bool {
    !protected_prompt || (role == Role::Companion && !guest_connected)
}

/// The evdev code of the keys that go to whatever has the focus.
fn code(k: Key) -> Option<u32> {
    use taunus_kbd as kbd;
    Some(match k {
        Key::Up => kbd::KEY_UP,
        Key::Down => kbd::KEY_DOWN,
        Key::Left => kbd::KEY_LEFT,
        Key::Right => kbd::KEY_RIGHT,
        Key::Ok => kbd::KEY_ENTER,
        Key::Back => kbd::KEY_ESC,
        Key::PlayPause => KEY_PLAYPAUSE,
        Key::Home | Key::Recents => return None,
    })
}

impl Shell {
    pub fn companion_request(&mut self, r: Request) {
        if r.m.starts_with("flow.") {
            return self.flow_request(r);
        }
        if !allowed(r.role, self.protected_prompt(), self.companion.guest()) {
            return;
        }
        let Request { conn, m, p, .. } = r;
        match m.as_str() {
            "remote.key" => {
                if let Ok(k) = serde_json::from_value::<KeyPress>(p) {
                    self.companion_press(conn, k.key, k.action == KeyAction::Down);
                }
            }
            "remote.text" => {
                if let Ok(t) = serde_json::from_value::<Text>(p) {
                    self.companion_type(&t.text);
                }
            }
            "remote.edit" => {
                if let (Ok(e), Some(proto)) = (serde_json::from_value::<Edit>(p), &self.proto) {
                    for _ in 0..e.delete {
                        proto.tap(taunus_kbd::KEY_BACKSPACE, 0);
                    }
                    if e.enter {
                        proto.tap(taunus_kbd::KEY_ENTER, 0);
                    }
                }
            }
            "remote.pointer" | "remote.scroll" => {
                if let (Ok(d), Some(proto)) = (serde_json::from_value::<Motion>(p), &self.proto) {
                    if m == "remote.pointer" {
                        proto.pointer_move(d.dx, d.dy);
                    } else {
                        proto.pointer_scroll(d.dx, d.dy);
                    }
                }
            }
            "remote.click" => {
                if self.nav.state == State::Off {
                    self.screen_on();
                } else if let Some(proto) = &self.proto {
                    proto.pointer_click();
                }
            }
            "remote.address_bar" => {
                let front = self.front().and_then(|h| self.tops.get(&h)).map(|t| t.app_id.clone());
                if let (Some("org.taunus.Browser"), Some(proto)) = (front.as_deref(), &self.proto) {
                    proto.tap(KEY_L, CTRL);
                }
            }
            _ => {}
        }
    }

    /// A prompt that a guest, or anyone while a guest watches, may not answer is on top.
    fn protected_prompt(&self) -> bool {
        use crate::overlays::Ask;
        let dialog = self.dialog_shows(|a| {
            matches!(
                a,
                Ask::DeveloperRoot | Ask::RootBoot | Ask::RootPick { .. } | Ask::TdtAuth { .. }
            )
        });
        // under the lock screen the keys go to the lock
        !self.lock.locked && (dialog || self.applock.asks_root())
    }

    fn companion_press(&mut self, conn: u64, key: Key, down: bool) {
        match key {
            Key::Home if down => self.home_key(),
            Key::Recents if down => {
                if self.nav.state == State::Off {
                    self.screen_on();
                } else if !self.lock.locked
                    && !self.in_setup()
                    && !self.w.dialog.window().is_visible()
                    && !self.applock.asking()
                {
                    self.show_recents();
                }
            }
            Key::Home | Key::Recents => {}
            k => {
                let Some(code) = code(k) else { return };
                let held = &mut self.companion.held.0;
                let was = held.iter().position(|h| h.1 == code);
                match (down, was) {
                    (true, None) => {
                        held.push((conn, code, Instant::now()));
                        self.companion_key(code, true);
                    }
                    (false, Some(i)) if held[i].0 == conn => {
                        held.remove(i);
                        self.companion_key(code, false);
                    }
                    _ => {}
                }
            }
        }
    }

    fn companion_key(&mut self, code: u32, pressed: bool) {
        // TV: the on-screen keyboard holds the keys; the phone's go the same way as the remote's
        if self.proto.as_ref().is_some_and(|p| p.keys_grabbed()) {
            self.osk_grab_key(code, pressed);
        } else if let Some(p) = &self.proto {
            p.key(code, pressed);
        }
    }

    fn companion_type(&mut self, text: &str) {
        let Some(proto) = self.proto.clone() else { return };
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                proto.tap(taunus_kbd::KEY_ENTER, 0);
            }
            let line: String = line.chars().filter(|c| !c.is_control()).collect();
            if line.is_empty() || (self.companion.field && proto.commit_text(&line)) {
                continue;
            }
            // no text field (a passcode pad, a web page that did not say): as keys, as far as the
            // layout has them
            for c in line.chars() {
                if let Some((code, mods)) = taunus_kbd::keys_for(c) {
                    proto.tap(code, mods);
                }
            }
        }
    }

    fn release_where(&mut self, gone: impl Fn(&(u64, u32, Instant)) -> bool) {
        let codes: Vec<u32> =
            self.companion.held.0.iter().filter(|h| gone(h)).map(|h| h.1).collect();
        self.companion.held.0.retain(|h| !gone(h));
        for c in codes {
            self.companion_key(c, false);
        }
    }

    /// Let go of every key phones hold (before a protected prompt takes the keys).
    pub fn companion_release(&mut self) {
        self.release_where(|_| true);
    }

    pub fn companion_release_of(&mut self, conn: u64) {
        self.release_where(|h| h.0 == conn);
    }

    pub fn companion_expire_keys(&mut self) {
        self.release_where(|h| h.2.elapsed() > MAX_HELD);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_prompts() {
        // nothing protected up: every phone's input counts
        for role in [Role::Setup, Role::Guest, Role::Companion] {
            assert!(allowed(role, false, true));
        }
        // rooted debugging, new computer: never a guest, not while one is connected
        assert!(!allowed(Role::Guest, true, true));
        assert!(!allowed(Role::Guest, true, false));
        assert!(!allowed(Role::Setup, true, false));
        assert!(!allowed(Role::Companion, true, true));
        assert!(allowed(Role::Companion, true, false));
    }
}
