//! Who gets the keyboard. Exactly one shell surface takes it (layer-shell `Exclusive`) at a time,
//! chosen from the shell's state; with none, labwc gives the keys to the app in front. Home sits on
//! the background layer, where labwc never gives exclusive focus, so a 1×1 surface on the top layer
//! ("taunus-keys") takes the keys for it and forwards them.
use crate::*;
use taunus_wl::{KeyEv, KeyKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Owner {
    #[default]
    None,
    Ring,
    Aod,
    Blackout,
    Lock,
    Auth,
    Dialog,
    Stage,
    Home,
}

/// What decides the owner (from the surfaces up and the navigation state).
#[derive(Clone, Copy, Default, Debug)]
pub struct Facts {
    pub ring: bool,
    pub aod: bool,
    pub blackout: bool,
    pub locked: bool,
    pub auth: bool,
    pub dialog: bool,
    pub recents: bool,
    pub home: bool,
}

/// Highest first: an alarm ringing, the screen off (any key wakes it), the lock screen, the
/// app-lock passcode, a system question, Recents, home.
pub fn owner(f: &Facts) -> Owner {
    match () {
        _ if f.ring => Owner::Ring,
        _ if f.aod => Owner::Aod,
        _ if f.blackout => Owner::Blackout,
        _ if f.locked => Owner::Lock,
        _ if f.auth => Owner::Auth,
        _ if f.dialog => Owner::Dialog,
        _ if f.recents => Owner::Stage,
        _ if f.home => Owner::Home,
        _ => Owner::None,
    }
}

/// [`Shell::keys_update`] on the next turn of the event loop (from code that holds parts of the
/// shell).
pub fn keys_soon() {
    later(|sh| sh.keys_update());
}

impl Shell {
    fn key_window(&self, o: Owner) -> Option<&slint::Window> {
        Some(match o {
            Owner::None => return None,
            Owner::Ring => self.w.ring.window(),
            Owner::Aod => self.w.aod.window(),
            Owner::Blackout => self.w.blackout.window(),
            Owner::Lock => self.w.lock.window(),
            Owner::Auth => self.w.auth.window(),
            Owner::Dialog => self.w.dialog.window(),
            Owner::Stage => self.w.stage.window(),
            Owner::Home => self.w.keys.window(),
        })
    }

    /// Give the keyboard to the surface that should have it. Run after anything that shows or hides
    /// one of them or changes the navigation state; only a change reaches the compositor.
    pub fn keys_update(&mut self) {
        let vis = |w: &slint::Window| w.is_visible();
        let f = Facts {
            ring: vis(self.w.ring.window()),
            aod: vis(self.w.aod.window()),
            blackout: vis(self.w.blackout.window()),
            locked: self.lock.locked && vis(self.w.lock.window()),
            auth: vis(self.w.auth.window()),
            dialog: vis(self.w.dialog.window()),
            recents: self.nav.state == State::Recents,
            home: self.nav.state == State::Home && !self.in_setup(),
        };
        let new = owner(&f);
        if new == self.keys_owner {
            return;
        }
        let set = |w: Option<&slint::Window>, k: KeyboardInteractivity| {
            if let Some(l) = w.and_then(layer_of) {
                l.update(|s| s.keyboard = k);
            }
        };
        set(self.key_window(self.keys_owner), KeyboardInteractivity::None);
        set(self.key_window(new), KeyboardInteractivity::Exclusive);
        self.keys_owner = new;
        // a shell surface over the app takes the keys: the on-screen keyboard (and on TV its key
        // grab) goes
        if !matches!(new, Owner::None | Owner::Home) {
            self.kbd_hide();
        }
        if new == Owner::Stage {
            self.recents_keys_begin();
        }
    }

    /// Hook every surface that takes keys up to the focus engine.
    pub fn setup_keys(&mut self) {
        let tv = taunus_core::form::form_factor() == taunus_core::form::FormFactor::Tv;
        let ff = if tv { FormFactor::Tv } else { FormFactor::Tab };
        each_theme!(self.w, |t| t.set_device_form_factor(ff));
        taunus_wl::set_key_filter(|w, ev| {
            let kind = match ev.kind {
                KeyKind::Press => taunus_focus::KeyKind::Press,
                KeyKind::Repeat => taunus_focus::KeyKind::Repeat,
                KeyKind::Release => taunus_focus::KeyKind::Release,
            };
            taunus_focus::pre_key(w, &ev.text, kind) == taunus_focus::Verdict::Swallow
        });
        taunus_wl::set_pointer_hook(taunus_focus::pointer);

        // over the wallpaper: white focus, dark content on it
        let (ink, on_ink) = (
            slint::Color::from_rgb_u8(0xff, 0xff, 0xff),
            slint::Color::from_rgb_u8(0x1b, 0x1b, 0x1f),
        );
        for t in [
            self.w.home.global::<Theme>(),
            self.w.lock.global::<Theme>(),
            self.w.auth.global::<Theme>(),
        ] {
            t.set_focus_ink(ink);
            t.set_focus_on_ink(on_ink);
        }
        let t = self.w.ring.global::<Theme>();
        t.set_focus_ink(ink);
        t.set_focus_on_ink(on_ink);

        taunus_theme::attach!(self.w.home, back = || later(|sh| sh.home_back()), osk = false);
        taunus_theme::attach!(self.w.dialog, back = || later(|sh| sh.dialog_back()), osk = false);
        taunus_theme::attach!(self.w.lock, back = || {}, osk = false);
        taunus_theme::attach!(self.w.auth, back = || later(|sh| sh.auth_cancel()), osk = false);
        taunus_theme::attach!(self.w.ring, back = || {}, osk = false);

        // home's keys come through the catcher
        if let Some(l) = layer_of(self.w.keys.window()) {
            let home = self.w.home.as_weak();
            l.set_key_handler(move |ev| {
                if let Some(h) = home.upgrade() {
                    taunus_wl::dispatch_key(h.window(), ev);
                }
                true
            });
            let home = self.w.home.as_weak();
            l.set_active_handler(move |on| {
                if let Some(h) = home.upgrade() {
                    h.window()
                        .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(on));
                }
            });
        }
        // screen off: any key wakes it (and does nothing else)
        for w in [self.w.aod.window(), self.w.blackout.window()] {
            if let Some(l) = layer_of(w) {
                l.set_key_handler(|ev: &KeyEv| {
                    if ev.kind == KeyKind::Press {
                        later(|sh| sh.screen_on());
                    }
                    true
                });
            }
        }
        if let Some(l) = layer_of(self.w.stage.window()) {
            l.set_key_handler(|ev| {
                let ev = ev.clone();
                later(move |sh| sh.recents_key(&ev));
                true
            });
        }
        let _ = self.w.keys.show();
        input(self.w.keys.window(), Some(&[]));
    }

    /// Back on home with nothing focused that takes it: close the power menu, the voice panel or
    /// Now Playing.
    fn home_back(&mut self) {
        self.w.home.set_power_open(false);
        if self.w.home.get_voice_shown() {
            self.voice_dismiss();
        } else if self.media.open {
            self.media_show(false);
        }
    }

    /// Home pressed on home: the first app again, menus closed, the grid at its start.
    pub fn home_reset(&mut self) {
        self.home_back();
        self.w.home.invoke_scroll_top();
        taunus_focus::reset(self.w.home.window());
    }

    /// Back in a system question: its safe answer (the first plain button), if it has one.
    fn dialog_back(&mut self) {
        let b = self.w.dialog.get_buttons();
        if let Some(i) = (0..b.row_count()).find(|&i| b.row_data(i).is_some_and(|b| b.kind == 0)) {
            self.dialog_answer(Some(i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_priority() {
        let all = Facts {
            ring: true,
            aod: true,
            blackout: true,
            locked: true,
            auth: true,
            dialog: true,
            recents: true,
            home: true,
        };
        assert_eq!(owner(&all), Owner::Ring);
        assert_eq!(owner(&Facts { ring: false, ..all }), Owner::Aod);
        assert_eq!(
            owner(&Facts { aod: false, blackout: true, locked: true, ..Facts::default() }),
            Owner::Blackout
        );
        assert_eq!(
            owner(&Facts {
                locked: true,
                auth: true,
                dialog: true,
                home: true,
                ..Facts::default()
            }),
            Owner::Lock
        );
        assert_eq!(owner(&Facts { auth: true, dialog: true, ..Facts::default() }), Owner::Auth);
        assert_eq!(
            owner(&Facts { dialog: true, recents: true, ..Facts::default() }),
            Owner::Dialog
        );
        assert_eq!(owner(&Facts { recents: true, home: true, ..Facts::default() }), Owner::Stage);
        assert_eq!(owner(&Facts { home: true, ..Facts::default() }), Owner::Home);
        assert_eq!(owner(&Facts::default()), Owner::None);
    }
}
