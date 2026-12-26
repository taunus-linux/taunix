//! What each question says: title, text, buttons with the answer each gives, and how long it waits.
use super::{Ask, RootInfo};
use crate::power::Power;
use crate::quickshare::Phase;
use crate::{DialogButton, Shell};
use taunus_core::rootdebug;
use taunus_i18n::t;

/// (title, body, buttons, the answer each button gives, seconds until unanswered counts)
type Content = (String, String, Vec<DialogButton>, Vec<Option<bool>>, Option<u64>);

impl Shell {
    pub(super) fn dialog_content(&self, a: &Ask) -> Content {
        let btn = |t: &str, kind: i32| DialogButton { text: t.into(), kind };
        match a {
            Ask::Developer => (
                t!("dialog.dev-title"),
                t!("dialog.dev-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("dialog.turn-on"), 1)],
                vec![None, Some(true)],
                None,
            ),
            Ask::DeveloperRoot => (
                t!("dialog.root-title"),
                t!("dialog.root-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("dialog.turn-on"), 1)],
                vec![None, Some(true)],
                None,
            ),
            Ask::RootBoot => (
                t!("dialog.root-on-title"),
                t!("dialog.root-on-body"),
                vec![btn(&t!("dialog.disable"), 0), btn(&t!("dialog.keep"), 1)],
                vec![Some(false), Some(true)],
                None,
            ),
            Ask::RootPick { keys, at } => {
                let (key, name) = &keys[*at % keys.len()];
                let name = if name.is_empty() { t!("dialog.computer") } else { name.clone() };
                let mut b = vec![btn(&t!("common.cancel"), 0)];
                let mut v = vec![None];
                if keys.len() > 1 {
                    b.push(btn(&t!("dialog.next-computer"), 0));
                    v.push(Some(false));
                }
                b.push(btn(&t!("dialog.use-computer"), 1));
                v.push(Some(true));
                (
                    t!("dialog.root-title"),
                    t!(
                        "dialog.root-pick-body",
                        rootdebug::LIFETIME / 3600,
                        name,
                        if keys.len() > 1 {
                            t!("dialog.of", at % keys.len() + 1, keys.len())
                        } else {
                            String::new()
                        },
                        rootdebug::fingerprint(key)
                    ),
                    b,
                    v,
                    None,
                )
            }
            Ask::RootInfo(why) => (
                t!("dialog.root-off-title"),
                match why {
                    RootInfo::Passcode => t!("dialog.root-passcode", rootdebug::MIN_PASSCODE),
                    RootInfo::PasscodeAgain => t!("dialog.root-passcode-again"),
                    RootInfo::NoComputer => t!("dialog.root-no-computer"),
                    RootInfo::Failed => t!("dialog.root-failed"),
                },
                vec![btn(&t!("dialog.ok"), 1)],
                vec![None],
                None,
            ),
            Ask::Update { wipe } => (
                t!("dialog.update-title"),
                format!(
                    "{}{}",
                    t!("dialog.update-body"),
                    if *wipe { t!("dialog.update-wipe") } else { String::new() }
                ),
                vec![],
                vec![],
                None,
            ),
            Ask::FactoryReset => (
                t!("dialog.erase-title"),
                t!("dialog.erase-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("dialog.erase-button"), 2)],
                vec![None, Some(true)],
                None,
            ),
            Ask::Erasing => {
                (t!("dialog.erasing-title"), t!("dialog.erasing-body"), vec![], vec![], None)
            }
            // unanswered is no
            Ask::Power { what, assistant } => {
                let (title, body, yes) = match what {
                    Power::Restart => (
                        t!("dialog.restart-title"),
                        t!("dialog.restart-body"),
                        btn(&t!("shell.restart"), 1),
                    ),
                    Power::Recovery => (
                        t!("dialog.recovery-title"),
                        t!("dialog.restart-body"),
                        btn(&t!("shell.restart"), 1),
                    ),
                    Power::Off => (
                        t!("dialog.poweroff-title"),
                        t!("dialog.poweroff-body"),
                        btn(&t!("shell.power-off"), 2),
                    ),
                };
                (
                    title,
                    if *assistant { t!("dialog.power-body") } else { body },
                    vec![btn(&t!("common.cancel"), 0), yes],
                    vec![None, Some(true)],
                    Some(60),
                )
            }
            Ask::PairPhone { name, .. } => (
                t!("phone.pair-title", name),
                t!("phone.pair-body"),
                vec![btn(&t!("common.cancel"), 0), btn(&t!("phone.pair"), 1)],
                vec![None, Some(true)],
                Some(110),
            ),
            Ask::TdtAuth { key, peer } => {
                let fp: Vec<&str> = (0..16).step_by(4).map(|i| &key[i..i + 4]).collect();
                (
                    t!("dialog.tdt-title"),
                    t!("dialog.tdt-body", peer, fp.join(":")),
                    vec![btn(&t!("dialog.deny"), 0), btn(&t!("dialog.allow"), 1)],
                    vec![None, Some(true)],
                    Some(60),
                )
            }
            // a card of its own (share.slint), whose buttons these number
            Ask::Share(transfer) => {
                let (buttons, values) = match self.share(transfer).map(|s| &s.phase) {
                    // Decline, another folder, Accept
                    Some(Phase::Asking) => (
                        vec![btn("", 0), btn("", 0), btn("", 1)],
                        vec![None, Some(false), Some(true)],
                    ),
                    // Hide, Cancel
                    Some(Phase::Receiving { .. }) => {
                        (vec![btn("", 0), btn("", 0)], vec![Some(true), Some(false)])
                    }
                    // Close, Open folder
                    Some(Phase::Saved) => (vec![btn("", 0), btn("", 1)], vec![None, Some(true)]),
                    // Close
                    _ => (vec![btn("", 0)], vec![None]),
                };
                (String::new(), String::new(), buttons, values, None)
            }
        }
    }
}
