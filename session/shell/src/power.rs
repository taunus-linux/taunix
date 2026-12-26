//! Restart and power off: from the home screen's power menu, and asked for by the assistant (`power
//! restart|off`). Both only ever put a question on the screen. Nothing happens without the tap on
//! its answer.
use crate::overlays::Ask;
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Restart,
    /// into the recovery system (debug builds)
    Recovery,
    Off,
}

impl Power {
    /// The home menu's names. A release shell never restarts into recovery.
    pub fn from_menu(id: &str) -> Option<Power> {
        match id {
            "reboot" => Some(Power::Restart),
            "recovery" if taunus_core::DEBUG_BUILD => Some(Power::Recovery),
            "off" => Some(Power::Off),
            _ => None,
        }
    }

    /// taunus-hwd does it (only root may signal init).
    pub fn run(self) {
        let (cmd, arg) = match self {
            Power::Restart => ("reboot", None),
            Power::Recovery => ("reboot", Some("recovery")),
            Power::Off => ("poweroff", None),
        };
        std::thread::spawn(move || {
            let mut c = std::process::Command::new(format!("/usr/local/bin/{cmd}"));
            c.args(arg);
            crate::report::check(cmd, c.status());
        });
    }
}

impl Shell {
    /// The assistant asks.
    pub fn power_ask(&mut self, arg: &str) {
        match arg {
            "restart" => self.power_question(Power::Restart, true),
            "off" => self.power_question(Power::Off, true),
            _ => {}
        }
    }

    pub fn power_question(&mut self, what: Power, assistant: bool) {
        if self.dialogs.has_power() {
            return;
        }
        if self.nav.state == State::Off {
            self.screen_on();
        }
        self.ask(Ask::Power { what, assistant });
    }
}

#[cfg(test)]
mod tests {
    use super::Power;

    #[test]
    fn menu_names() {
        assert_eq!(Power::from_menu("off"), Some(Power::Off));
        assert_eq!(Power::from_menu("reboot"), Some(Power::Restart));
        assert_eq!(Power::from_menu("recovery").is_some(), taunus_core::DEBUG_BUILD);
        assert_eq!(Power::from_menu("anything else"), None, "never turns the device off");
    }
}
