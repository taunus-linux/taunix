//! Restart and power off: from the home screen's power menu, and asked for by the assistant (`power
//! restart|off`), which only ever puts a question on the screen. Nothing happens without the tap on
//! Yes.
use crate::overlays::Ask;
use crate::*;

impl Shell {
    pub fn power_ask(&mut self, arg: &str) {
        let restart = match arg {
            "restart" => true,
            "off" => false,
            _ => return,
        };
        if self.dialogs.has_power() {
            return;
        }
        if self.nav.state == State::Off {
            self.screen_on();
        }
        self.ask(Ask::Power { restart });
    }
}

/// taunus-hwd does it (only root may signal init).
pub fn run(cmd: &'static str, arg: Option<&'static str>) {
    std::thread::spawn(move || {
        let mut c = std::process::Command::new(format!("/usr/local/bin/{cmd}"));
        c.args(arg);
        crate::report::check(cmd, c.status());
    });
}
