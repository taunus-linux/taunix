//! What the answer to a question does.
use super::Ask;
use crate::{with, Shell};
use slint::ComponentHandle;
use taunus_core::tdt;

impl Shell {
    /// The auth service took the factory reset: it left the marker and restarts the device; the
    /// user partition is formatted on the way up (taunus-datamount).
    pub fn factory_reset_erasing(&mut self) {
        eprintln!("taunus-shell: factory reset");
        let _ = self.w.dialog.hide();
        crate::keys::keys_soon();
        self.dialogs.current = None;
        self.dialogs.queue.clear();
        self.ask(Ask::Erasing);
    }

    /// No passcode set: ask the auth service straight away. If it says no the dialog goes away
    /// again.
    pub(super) fn factory_reset_run(&mut self) {
        self.factory_reset_erasing();
        std::thread::spawn(|| {
            let r = taunus_core::attest::service("factory-reset -");
            if r.as_deref() != Ok("ok") {
                eprintln!("taunus-shell: factory reset failed: {r:?}");
                let _ = slint::invoke_from_event_loop(|| {
                    with(|sh| sh.dialog_answer(None));
                });
            }
        });
    }

    pub(crate) fn dialog_answer(&mut self, button: Option<usize>) {
        let Some((ask, values, _)) = self.dialogs.current.take() else { return };
        let v = button.and_then(|i| values.get(i).copied()).flatten();
        match ask {
            Ask::Developer => {
                if v == Some(true) {
                    self.set_developer(true)
                }
            }
            Ask::DeveloperRoot => {
                if v == Some(true) {
                    self.root_on_all()
                }
            }
            Ask::RootBoot => {
                if v == Some(true) {
                    Self::authd("rootdebug keep".into(), |sh, r| match r.as_deref() {
                        Ok("ok") => sh.root_done(),
                        _ => eprintln!("taunus-shell: rooted debugging keep: {r:?}"),
                    });
                } else {
                    Self::root_off();
                }
            }
            Ask::RootPick { keys, at } => match v {
                Some(true) => {
                    let (key, name) = keys[at % keys.len()].clone();
                    self.root_passcode(key, name);
                }
                Some(false) => self.ask(Ask::RootPick { at: (at + 1) % keys.len(), keys }),
                None => {}
            },
            Ask::RootInfo(_) => {}
            Ask::Power { restart } => {
                if v == Some(true) {
                    crate::power::run(if restart { "reboot" } else { "poweroff" }, None);
                }
            }
            Ask::Update { .. } | Ask::Erasing => {}
            // the question first, then the passcode (if there is one): the auth service checks it
            // and erases
            Ask::FactoryReset => {
                if v == Some(true) {
                    if !self.pc.none() {
                        self.factory_reset_passcode();
                    } else {
                        self.factory_reset_run();
                        return;
                    }
                }
            }
            Ask::Share(transfer) => self.share_answered(transfer, v),
            Ask::PairPhone { conn, name, nonce } => {
                self.pair_answered(conn, name, nonce, v == Some(true))
            }
            Ask::TdtAuth { key, peer } => {
                if v == Some(true) {
                    let mut keys: Vec<(String, String)> =
                        tdt::keys().into_iter().filter(|(k, _)| *k != key).collect();
                    keys.push((key.clone(), peer));
                    if let Err(e) = tdt::save_keys(&keys) {
                        eprintln!("taunus-shell: tdt keys: {e}");
                    }
                    // debug builds: rooted debugging that is on includes it
                    self.developer_root_add(&key);
                }
                let answer = if v == Some(true) { "allow" } else { "deny" };
                crate::report::check("tdt answer", tdt::answer(&key, answer));
            }
        }
        // an answer may have asked the next question already
        if self.dialogs.current.is_some() {
            return;
        }
        if self.dialogs.queue.is_empty() {
            let _ = self.w.dialog.hide();
            crate::keys::keys_soon();
        } else {
            self.dialog_next();
        }
    }
}
