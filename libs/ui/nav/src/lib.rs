//! Navigation state machine of the Taunus shell.
//!
//! `no_std`, no GUI, no Wayland: taunus-shell asks
//! [`Nav::fire`] before every action that changes what is on screen. An event is only accepted if
//! [`target`] has an entry for (state, event); otherwise it is rejected and the shell must not
//! perform the action. Nothing else is reachable.
//!
//! - `Home`     the shell's own home screen (a layer surface, never an app window)
//! - `App`      an app window is on screen
//! - `Drag`     finger on the pill, swiping up (card follows the finger)
//! - `Recents`  recents carousel is up
//! - `Off`      screen off, waiting for a tap
//!
//! Home vs App is not decided by the shell: the compositor says whether an app window is visible
//! (events `AppShown` / `AppGone`, sent after the window list settled). Apps are never the
//! launcher, the launcher is never an app. While an overlay state is active, `under` is the base
//! state (Home or App) the overlay returns to.
#![no_std]

use core::ffi::CStr;

/// What is on screen (see the module docs).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum State {
    Home,
    App,
    Drag,
    Recents,
    Off,
}

/// Something that wants to change what is on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum Event {
    AppGone,
    AppShown,
    Cleared,
    Close,
    DragStart,
    GoHome,
    Hold,
    QuickSwitch,
    ReleaseCancel,
    ReleaseHome,
    ScreenOff,
    ScreenOn,
    Select,
    ShowRecents,
}

impl State {
    pub const ALL: [State; 5] = [State::Home, State::App, State::Drag, State::Recents, State::Off];
    pub const BASE: [State; 2] = [State::Home, State::App];

    /// Home or App, i.e. not an overlay.
    pub fn is_base(self) -> bool {
        matches!(self, State::Home | State::App)
    }
    pub fn cname(self) -> &'static CStr {
        [c"home", c"app", c"drag", c"recents", c"off"][self as usize]
    }
    pub fn name(self) -> &'static str {
        self.cname().to_str().unwrap_or("?")
    }
    pub fn from_index(i: u8) -> Option<State> {
        Self::ALL.get(i as usize).copied()
    }
    pub fn from_name(s: &str) -> Option<State> {
        Self::ALL.into_iter().find(|x| x.name() == s)
    }
}

impl Event {
    /// Sorted by name (the order the shell's log and tests list them in).
    pub const ALL: [Event; 14] = [
        Event::AppGone,
        Event::AppShown,
        Event::Cleared,
        Event::Close,
        Event::DragStart,
        Event::GoHome,
        Event::Hold,
        Event::QuickSwitch,
        Event::ReleaseCancel,
        Event::ReleaseHome,
        Event::ScreenOff,
        Event::ScreenOn,
        Event::Select,
        Event::ShowRecents,
    ];

    pub fn cname(self) -> &'static CStr {
        [
            c"app_gone",
            c"app_shown",
            c"cleared",
            c"close",
            c"drag_start",
            c"go_home",
            c"hold",
            c"quick_switch",
            c"release_cancel",
            c"release_home",
            c"screen_off",
            c"screen_on",
            c"select",
            c"show_recents",
        ][self as usize]
    }
    pub fn name(self) -> &'static str {
        self.cname().to_str().unwrap_or("?")
    }
    pub fn from_index(i: u8) -> Option<Event> {
        Self::ALL.get(i as usize).copied()
    }
    pub fn from_name(s: &str) -> Option<Event> {
        Self::ALL.into_iter().find(|x| x.name() == s)
    }
}

/// Where an accepted event leads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    To(State),
    /// back to whatever was under the overlay
    Under,
}

/// The transition table. `None` = event not allowed in this state.
pub fn target(s: State, e: Event) -> Option<Target> {
    use Event::*;
    use State::*;
    use Target::*;
    Some(match (s, e) {
        // the compositor's word on whether an app window is visible: accepted everywhere, only
        // Home/App change state, overlays just update `under`
        (Home, AppShown) => To(App),
        (_, AppShown) => To(s),
        (App, AppGone) => To(Home),
        (_, AppGone) => To(s),
        // swipe up from the pill
        (Home | App, DragStart) => To(Drag),
        (Drag, ReleaseHome) => To(Home),
        (Drag, ReleaseCancel) => Under,
        (Drag, Hold) => To(Recents), // swipe up and hold
        // opening / closing recents without a gesture
        (Home | App, ShowRecents) => To(Recents),
        (Recents, Close) => Under,
        (Recents, Select) => To(App), // tapped a card: that app comes up
        (Recents, Cleared) => To(Home), // last card dismissed
        // home / switching
        (Home | App | Recents, GoHome) => To(Home),
        (Home | App, QuickSwitch) => To(s), // stays put, the compositor decides
        // screen off
        (Home | App | Recents, ScreenOff) => To(Off),
        (Off, ScreenOn) => Under,
        _ => return None,
    })
}

/// Result of [`Nav::fire`] for an accepted event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fired {
    pub from: State,
    pub to: State,
    /// state or `under` changed (the shell redraws / syncs on this)
    pub changed: bool,
}

/// Current state plus the base state below an overlay (equal to `state` in Home and App).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Nav {
    pub state: State,
    pub under: State,
}

impl Default for Nav {
    fn default() -> Self {
        Nav { state: State::Home, under: State::Home }
    }
}

impl Nav {
    /// Whether [`Nav::fire`] would accept `e` now.
    pub fn can(&self, e: Event) -> bool {
        target(self.state, e).is_some()
    }

    /// Apply an event. `None` = not allowed in this state (nothing changed).
    pub fn fire(&mut self, e: Event) -> Option<Fired> {
        let t = target(self.state, e)?;
        let (old, old_under) = (self.state, self.under);
        let to = match t {
            Target::To(s) => s,
            Target::Under => self.under,
        };
        match e {
            Event::AppShown => self.under = State::App,
            Event::AppGone => self.under = State::Home,
            _ if old.is_base() && !to.is_base() => self.under = old, // entering an overlay
            _ => {}
        }
        if to.is_base() {
            self.under = to;
        }
        self.state = to;
        debug_assert!(self.under.is_base());
        Some(Fired { from: old, to, changed: (self.state, self.under) != (old, old_under) })
    }
}
