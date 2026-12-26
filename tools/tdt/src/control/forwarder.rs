//! Turns events of the grabbed input devices into control commands (and notices Ctrl+Alt+Esc).
use super::command::Command;
use std::collections::BTreeSet;

pub(super) const EV_KEY: u16 = 1;
pub(super) const EV_REL: u16 = 2;
pub(super) const REL_X: u16 = 0;
pub(super) const REL_Y: u16 = 1;
pub(super) const BTN_LEFT: u16 = 0x110;
const EV_SYN: u16 = 0;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const KEY_ESC: u16 = 1;
const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTALT: u16 = 56;
const BTN_LAST: u16 = 0x117;

/// What the grabbed devices have done so far, as commands for the device.
#[derive(Default)]
pub(super) struct Forwarder {
    pub(super) grabbed: bool,
    down: BTreeSet<u16>,
    sent_keys: BTreeSet<u16>,
    sent_buttons: BTreeSet<u16>,
    dx: i32,
    dy: i32,
}

impl Forwarder {
    /// The state right after the devices were grabbed: nothing held, nothing sent.
    pub(super) fn grabbing() -> Forwarder {
        Forwarder { grabbed: true, ..Default::default() }
    }

    /// One input event; returns the commands to send and whether the grab should be toggled.
    pub(super) fn event(&mut self, kind: u16, code: u16, value: i32) -> (Vec<Command>, bool) {
        let mut out = Vec::new();
        match kind {
            EV_KEY if value != 2 => {
                let on = value != 0;
                if on {
                    self.down.insert(code);
                } else {
                    self.down.remove(&code);
                }
                if on
                    && code == KEY_ESC
                    && self.down.contains(&KEY_LEFTCTRL)
                    && self.down.contains(&KEY_LEFTALT)
                {
                    return (out, true);
                }
                if self.grabbed {
                    if (BTN_LEFT..=BTN_LAST).contains(&code) {
                        if on {
                            self.sent_buttons.insert(code)
                        } else {
                            self.sent_buttons.remove(&code)
                        };
                        out.push(Command::Button(code as u32, on));
                    } else {
                        if on {
                            self.sent_keys.insert(code)
                        } else {
                            self.sent_keys.remove(&code)
                        };
                        out.push(Command::Key(code as u32, on));
                    }
                }
            }
            EV_REL if self.grabbed => match code {
                REL_X => self.dx += value,
                REL_Y => self.dy += value,
                REL_WHEEL => out.push(Command::Axis(-value as f64, 0.0)),
                REL_HWHEEL => out.push(Command::Axis(0.0, value as f64)),
                _ => {}
            },
            EV_SYN if (self.dx, self.dy) != (0, 0) => {
                out.push(Command::Rel(self.dx as f64, self.dy as f64));
                (self.dx, self.dy) = (0, 0);
            }
            _ => {}
        }
        (out, false)
    }

    /// Lift everything the device still thinks is held.
    pub(super) fn release_all(&mut self) -> Vec<Command> {
        let keys =
            std::mem::take(&mut self.sent_keys).into_iter().map(|c| Command::Key(c as u32, false));
        let buttons = std::mem::take(&mut self.sent_buttons)
            .into_iter()
            .map(|c| Command::Button(c as u32, false));
        keys.chain(buttons).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(f: &mut Forwarder, evs: &[(u16, u16, i32)]) -> Vec<String> {
        evs.iter().flat_map(|&(t, c, v)| f.event(t, c, v).0).map(|c| c.to_string()).collect()
    }

    #[test]
    fn motion_is_batched_per_sync() {
        let mut f = Forwarder { grabbed: true, ..Default::default() };
        let out = feed(
            &mut f,
            &[(EV_REL, REL_X, 3), (EV_REL, REL_Y, -2), (EV_SYN, 0, 0), (EV_SYN, 0, 0)],
        );
        assert_eq!(out, vec!["r 3 -2"]);
    }

    #[test]
    fn buttons_keys_and_wheel() {
        let mut f = Forwarder { grabbed: true, ..Default::default() };
        let out = feed(
            &mut f,
            &[(EV_KEY, BTN_LEFT, 1), (EV_KEY, 30, 1), (EV_KEY, 30, 2), (EV_REL, REL_WHEEL, 1)],
        );
        assert_eq!(out, vec!["b 272 1", "k 30 1", "a -1 0"]);
        assert_eq!(f.release_all().len(), 2);
    }

    #[test]
    fn combo_toggles_and_nothing_flows_while_released() {
        let mut f = Forwarder { grabbed: true, ..Default::default() };
        feed(&mut f, &[(EV_KEY, KEY_LEFTCTRL, 1), (EV_KEY, KEY_LEFTALT, 1)]);
        assert!(f.event(EV_KEY, KEY_ESC, 1).1);
        f.grabbed = false;
        assert!(feed(&mut f, &[(EV_KEY, 30, 1), (EV_REL, REL_X, 5), (EV_SYN, 0, 0)]).is_empty());
    }
}
