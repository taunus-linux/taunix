//! A companion phone (docs/COMPANION.md): the connection to taunus-linkd, the cards it asks for,
//! its input, and what a connected guest changes (guest lock, no rooted-debugging answers).
pub mod cards;
mod flows;
mod input;

use crate::*;
use taunus_companion_ipc::{ClientKind, FromLink, Peer, ToLink};
use taunus_companion_proto::api::{FieldKind, InputFocus, InputPointer};
use taunus_companion_proto::Role;

/// Apps that ask for the passcode while a guest is connected.
const GUEST_LOCKED: &[&str] =
    &[taunus_core::SETTINGS_APP_ID, "org.taunus.Files", "org.taunus.FileChooser"];
const BROWSER_APP_ID: &str = "org.taunus.Browser";

/// No marker there is the normal case.
fn remove_marker(path: std::path::PathBuf) {
    let gone = std::fs::remove_file(path);
    if !matches!(&gone, Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        crate::report::check("removing the guest marker", gone);
    }
}

#[derive(Default)]
pub struct Companion {
    tx: Option<taunus_companion_ipc::Sender>,
    peers: Vec<Peer>,
    /// keys phones hold down
    held: input::Held,
    field: bool,
    pointer: bool,
    /// the last (passcode, setup done) told
    told: Option<(bool, bool)>,
    timer: Option<slint::Timer>,
    flow: Option<flows::Running>,
}

impl Companion {
    pub fn guest(&self) -> bool {
        self.peers.iter().any(|p| p.role == Role::Guest)
    }

    pub fn send(&self, m: ToLink) {
        if let Some(tx) = &self.tx {
            crate::report::check("taunus-linkd", tx.send(&m));
        }
    }

    fn event(&self, name: &str, p: impl serde::Serialize) {
        if let Ok(p) = serde_json::to_value(p) {
            self.send(ToLink::Event { name: name.into(), p, conn: None });
        }
    }
}

enum Link {
    Up(taunus_companion_ipc::Sender),
    Message(FromLink),
    Down,
}

/// Stays connected to linkd (which may start later, or not be there at all).
fn link_thread() {
    let spawned = std::thread::Builder::new().name("taunus-link".into()).spawn(|| {
        let tell = |l: Link| {
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| sh.companion_link(l));
            });
        };
        loop {
            if let Ok((tx, rx)) = taunus_companion_ipc::connect(ClientKind::Shell) {
                tell(Link::Up(tx));
                for m in rx {
                    tell(Link::Message(m));
                }
                tell(Link::Down);
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
    crate::report::check("companion thread", spawned);
}

impl Shell {
    pub fn setup_companion(&mut self) {
        cards::setup(self);
        // a marker left by a shell that ended with a guest connected
        remove_marker(taunus_core::paths::guest_marker());
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(2), || {
            with(|sh| sh.companion_tick());
        });
        self.companion.timer = Some(t);
        link_thread();
    }

    fn companion_link(&mut self, l: Link) {
        match l {
            Link::Up(tx) => {
                self.companion.tx = Some(tx);
                self.companion.told = None;
                self.companion_tick();
                self.companion_front(true);
            }
            Link::Down => {
                self.companion.tx = None;
                self.companion_release();
                self.code_card(None);
                self.pair_card(None);
                self.companion_peers(Vec::new());
            }
            Link::Message(m) => match m {
                FromLink::Phones(p) => self.companion_peers(p),
                FromLink::Code(c) => self.code_card(c),
                FromLink::Pair(p) => self.pair_card(p),
                FromLink::Request(r) => self.companion_request(r),
                FromLink::Gone(conn) => self.companion_release_of(conn),
                FromLink::Transfer { .. } | FromLink::Admin(_) => {}
            },
        }
    }

    /// Tell linkd whether there is a passcode and whether Setup is done (it decides roles by it).
    fn companion_tick(&mut self) {
        self.companion_expire_keys();
        if self.companion.tx.is_none() {
            return;
        }
        // unknown counts as none here: no guests until the auth service says there is a passcode
        let passcode = self.pc.digits() > 0;
        let seen = Settings::load();
        let done =
            !self.in_setup() && seen.get("setup_seen").is_some_and(|s| s.get("security").is_some());
        if self.companion.told != Some((passcode, done)) {
            self.companion.told = Some((passcode, done));
            self.companion.send(ToLink::State { passcode, setup_done: done });
        }
    }

    fn companion_peers(&mut self, peers: Vec<Peer>) {
        let guest_before = self.companion.guest();
        let any_before = !self.companion.peers.is_empty();
        self.companion.peers = peers;
        let guest = self.companion.guest();
        if guest != guest_before {
            eprintln!(
                "taunus-shell: guest {}",
                if guest { "connected: Settings and Files ask for the passcode" } else { "gone" }
            );
            // the assistant's tools read this (session/skills)
            let marker = taunus_core::paths::guest_marker();
            if guest {
                crate::report::check("guest marker", std::fs::write(marker, ""));
                self.applock_forget();
            } else {
                remove_marker(marker);
            }
            self.applock_check();
        }
        let any = !self.companion.peers.is_empty();
        if any != any_before {
            self.privacy_set_phone(any);
        }
    }

    /// While a guest is connected these apps are locked, whatever the app lock list says.
    pub fn guest_locks(&self, app_id: &str) -> bool {
        self.companion.guest() && GUEST_LOCKED.contains(&app_id) && !self.pc.none()
    }

    /// An app's text field got or lost the focus, or says more about itself.
    pub fn companion_text_input(&mut self, on: bool) {
        if !on && self.companion.field {
            self.companion.field = false;
            self.companion.event("input.focus", InputFocus::default());
        }
    }

    pub fn companion_field(&mut self, f: proto::Field) {
        self.companion.field = true;
        let kind = if f.password {
            FieldKind::Password
        } else if f.url {
            FieldKind::Url
        } else {
            FieldKind::Text
        };
        self.companion.event("input.focus", InputFocus { active: true, kind, text: f.text });
    }

    /// The app in front changed: the browser is used with a pointer.
    pub fn companion_front(&mut self, anyway: bool) {
        let pointer = self.nav.state == State::App
            && self
                .front()
                .and_then(|h| self.tops.get(&h))
                .is_some_and(|t| t.app_id == BROWSER_APP_ID);
        if pointer != self.companion.pointer || anyway {
            self.companion.pointer = pointer;
            self.companion.event("input.pointer", InputPointer { active: pointer });
        }
    }
}
