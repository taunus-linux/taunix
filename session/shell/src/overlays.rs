//! What lies over the apps: info banner (+ the hardware keys that feed it), lock screen, dialogs,
//! screenshots.
mod answers;
mod banner;
mod content;
mod dialogs;
mod hwkeys;
mod lock;
mod screenshot;

pub use banner::Hud;
pub use hwkeys::{start_hwkeys, HwEvent};
pub use lock::Lock;

use crate::Shell;
use slint::ComponentHandle;
use taunus_wl::Touch;

// ------------------------------------------------------------------ dialogs

/// What a dialog asks; the answer goes to `Shell::answered`.
#[derive(Clone, Debug)]
pub enum Ask {
    Developer,
    /// debug builds: rooted debugging after a tap
    DeveloperRoot,
    /// debug builds: it was on before the restart
    RootBoot,
    /// release builds: which allowed computer gets rooted debugging (one at a time, with its
    /// fingerprint)
    RootPick {
        keys: Vec<(String, String)>,
        at: usize,
    },
    /// why rooted debugging could not be turned on
    RootInfo(RootInfo),
    TdtAuth {
        key: String,
        peer: String,
    },
    /// a system update is being installed (shown by `cargo xtask deploy`); no buttons, it ends with
    /// the restart
    Update {
        wipe: bool,
    },
    /// Settings › About › Factory reset: are you sure? (the passcode comes after)
    FactoryReset,
    /// the reset has been started; no buttons, it ends with the restart
    Erasing,
    /// restart or turn off the device: from the home menu, or the assistant wants to (power.rs)
    Power {
        what: crate::power::Power,
        assistant: bool,
    },
    /// a phone wants to become a companion (companion/): yes, then the passcode
    PairPhone {
        conn: u64,
        name: String,
        nonce: String,
    },
    /// something a phone sends (quickshare/): asked, followed, reported
    Share(zbus::zvariant::OwnedObjectPath),
}

#[derive(Clone, Copy, Debug)]
pub enum RootInfo {
    /// no passcode, or a shorter one than rootdebug::MIN_PASSCODE
    Passcode,
    /// the auth service has no passcode yet (set before it kept its own copy)
    PasscodeAgain,
    NoComputer,
    Failed,
}

#[derive(Default)]
pub struct Dialogs {
    queue: Vec<Ask>,
    pub shares: Vec<crate::quickshare::Share>,
    current: Option<(Ask, Vec<Option<bool>>, u64)>,
    serial: u64,
    /// reads the update's progress while its dialog is up
    progress_timer: Option<slint::Timer>,
}

impl Shell {
    pub fn setup_overlays(&mut self) {
        self.w.lock.on_digit(|d| {
            let d = d.to_string();
            crate::later(move |sh| sh.lock_digit(&d))
        });
        self.w.lock.on_back(|| crate::later(|sh| sh.lock_back()));
        self.w.dialog.on_answer(|i| crate::later(move |sh| sh.dialog_answer(Some(i as usize))));
        if let Some(l) = crate::layer_of(self.w.blackout.window()) {
            l.set_touch_handler(|t| {
                if matches!(t, Touch::Up { .. }) {
                    crate::later(|sh| sh.screen_on());
                }
            });
        }
    }
}
