//! Who may call and receive what, over which link. taunus-linkd enforces this; the app reads the
//! same rules to show only what works.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// connected, nothing proven
    #[default]
    None,
    /// typed the code on a device that was never claimed
    Setup,
    /// typed the code
    Guest,
    /// added at the end of Setup or with the passcode
    Companion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Bluetooth,
    Wifi,
}

const NONE: u8 = 1;
const SETUP: u8 = 2;
const GUEST: u8 = 4;
const COMPANION: u8 = 8;
const REMOTE: u8 = SETUP | GUEST | COMPANION;

/// Every method of protocol version 1 and the roles that may call it.
const METHODS: &[(&str, u8)] = &[
    ("code.start", NONE),
    ("code.pake", NONE),
    ("code.confirm", NONE),
    ("pair.request", GUEST),
    ("unpair", SETUP | GUEST | COMPANION),
    ("remote.key", REMOTE),
    ("remote.text", REMOTE),
    ("remote.edit", REMOTE),
    ("remote.pointer", REMOTE),
    ("remote.click", REMOTE),
    ("remote.scroll", REMOTE),
    ("remote.address_bar", REMOTE),
    ("audio.get", GUEST | COMPANION),
    ("audio.set", GUEST | COMPANION),
    ("system.screen_off", GUEST | COMPANION),
    ("setup.lead", SETUP),
    ("setup.passcode", SETUP),
    ("setup.finish", SETUP),
    ("wifi.scan", SETUP | COMPANION),
    ("wifi.join", SETUP | COMPANION),
    ("wifi.status", COMPANION),
    ("wifi.disconnect", COMPANION),
    ("bt.status", COMPANION),
    ("bt.discover", COMPANION),
    ("bt.action", COMPANION),
    ("bt.visible", COMPANION),
    ("bt.pair_answer", COMPANION),
    ("status", COMPANION),
    ("subscribe", COMPANION),
    ("settings.schema", COMPANION),
    ("settings.get", COMPANION),
    ("settings.set", COMPANION),
    ("flow.open", COMPANION),
    ("flow.cancel", COMPANION),
    ("accounts.list", COMPANION),
    ("accounts.add", COMPANION),
    ("accounts.remove", COMPANION),
    ("accounts.calendar", COMPANION),
    ("accounts.sync", COMPANION),
    ("accounts.model", COMPANION),
    ("accounts.login", COMPANION),
    ("speech.list", COMPANION),
    ("speech.download", COMPANION),
    ("speech.cancel", COMPANION),
    ("speech.remove", COMPANION),
    ("speech.use", COMPANION),
    ("phones.list", COMPANION),
    ("phones.remove", COMPANION),
    ("developer.computers", COMPANION),
    ("developer.remove_computer", COMPANION),
    ("files.list", COMPANION),
    ("files.stat", COMPANION),
    ("files.mkdir", COMPANION),
    ("files.rename", COMPANION),
    ("files.delete", COMPANION),
    ("files.thumb", COMPANION),
    ("system.restart", COMPANION),
    ("system.poweroff", COMPANION),
    ("system.new_wallpaper", COMPANION),
    ("system.keyboard", COMPANION),
    ("system.run_setup", COMPANION),
    ("system.open", COMPANION),
    ("update.status", COMPANION),
    ("update.check", COMPANION),
    ("update.install", COMPANION),
];

/// Every event and the roles that receive it.
const EVENTS: &[(&str, u8)] = &[
    ("role", NONE | REMOTE),
    ("pair.failed", GUEST),
    ("input.focus", REMOTE),
    ("input.pointer", REMOTE),
    ("audio.changed", GUEST | COMPANION),
    ("wifi.state", SETUP | COMPANION),
    ("bt.state", COMPANION),
    ("settings.changed", COMPANION),
    ("flow.done", COMPANION),
    ("accounts.state", COMPANION),
    ("speech.state", COMPANION),
    ("update.state", COMPANION),
];

impl Role {
    fn bit(self) -> u8 {
        match self {
            Role::None => NONE,
            Role::Setup => SETUP,
            Role::Guest => GUEST,
            Role::Companion => COMPANION,
        }
    }

    /// Whether this role may call `method` over `link`. Over Wi-Fi only companions do anything;
    /// files need Wi-Fi.
    pub fn may(self, method: &str, link: Link) -> bool {
        if link == Link::Wifi && self != Role::Companion {
            return false;
        }
        if link == Link::Bluetooth && method.starts_with("files.") {
            return false;
        }
        METHODS.iter().any(|(m, roles)| *m == method && roles & self.bit() != 0)
    }

    /// Whether this role is sent the event.
    pub fn receives(self, event: &str) -> bool {
        EVENTS.iter().any(|(e, roles)| *e == event && roles & self.bit() != 0)
    }
}

/// A method of this protocol version (else the reply is `unsupported`, not `forbidden`).
pub fn known(method: &str) -> bool {
    METHODS.iter().any(|(m, _)| *m == method)
}

pub fn methods() -> impl Iterator<Item = &'static str> {
    METHODS.iter().map(|m| m.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Link::{Bluetooth as Bt, Wifi};

    fn allowed(role: Role, link: Link) -> Vec<&'static str> {
        methods().filter(|m| role.may(m, link)).collect()
    }

    #[test]
    fn per_role() {
        assert_eq!(allowed(Role::None, Bt), ["code.start", "code.pake", "code.confirm"]);
        let setup = allowed(Role::Setup, Bt);
        assert!(
            setup.iter().all(|m| m.starts_with("remote.")
                || [
                    "unpair",
                    "setup.lead",
                    "setup.passcode",
                    "setup.finish",
                    "wifi.scan",
                    "wifi.join"
                ]
                .contains(m)),
            "{setup:?}"
        );
        let guest = allowed(Role::Guest, Bt);
        let extra = ["unpair", "pair.request", "audio.get", "audio.set", "system.screen_off"];
        assert!(guest.iter().all(|m| m.starts_with("remote.") || extra.contains(m)), "{guest:?}");
        for m in [
            "files.list",
            "settings.set",
            "wifi.join",
            "system.poweroff",
            "flow.open",
            "phones.remove",
        ] {
            assert!(!Role::Guest.may(m, Bt), "{m}");
        }
        for role in [Role::None, Role::Setup, Role::Guest] {
            assert!(allowed(role, Wifi).is_empty(), "{role:?} over Wi-Fi");
        }
    }

    #[test]
    fn companions_and_files() {
        assert!(Role::Companion.may("files.list", Wifi) && !Role::Companion.may("files.list", Bt));
        assert!(Role::Companion.may("settings.set", Bt));
        assert!(!Role::Companion.may("code.start", Bt) && !Role::Companion.may("nope", Wifi));
        assert!(known("settings.set") && !known("nope"));
    }

    #[test]
    fn events() {
        assert!(Role::Guest.receives("input.focus") && !Role::Guest.receives("settings.changed"));
        assert!(Role::Setup.receives("wifi.state") && !Role::Guest.receives("wifi.state"));
        assert!(Role::None.receives("role") && !Role::None.receives("input.focus"));
    }
}
