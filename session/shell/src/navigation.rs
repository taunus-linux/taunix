//! Moving between home, the apps and Recents: every step asks the state machine first.
use crate::appopen::load_apps;
use crate::*;

impl Shell {
    // ---- navigation
    /// Ask the state machine; false = not allowed now (do nothing).
    pub fn fire(&mut self, e: Ev) -> bool {
        match self.nav.fire(e) {
            Some(f) => {
                if f.changed {
                    eprintln!(
                        "taunus-shell: {} {} -> {} (under {})",
                        e.name(),
                        f.from.name(),
                        f.to.name(),
                        self.nav.under.name()
                    );
                    self.sync_wallpaper();
                    self.keys_update();
                }
                true
            }
            None => false,
        }
    }

    pub(super) fn sync_wallpaper(&mut self) {
        let in_app = self.nav.state == State::App;
        if in_app != self.w.home.get_in_app() {
            self.w.home.set_in_app(in_app);
            input(self.w.home.window(), if in_app { Some(&[]) } else { None });
        }
        if self.nav.state == State::Home {
            load_apps();
            self.w.home.set_setup_ending(false);
        }
        self.refresh_backdrop();
    }

    pub fn go_home(&mut self, via_gesture: bool) {
        self.opener = None;
        if !via_gesture {
            self.snapshot_front();
            if !self.fire(Ev::GoHome) {
                return;
            }
        }
        self.quiet_until = Instant::now() + Duration::from_millis(500);
        self.update_chrome();
        if !via_gesture {
            self.stage_dismiss();
        }
        self.kbd_hide();
        self.minimize_all();
    }

    /// Flick along the pill: jump to the previous app.
    pub fn quick_switch(&mut self) {
        self.opener = None;
        let order = self.ordered();
        self.snapshot_front();
        if !self.fire(Ev::QuickSwitch) {
            return;
        }
        let target =
            if self.front().is_some() && order.len() > 1 { order.get(1) } else { order.first() };
        if let Some(t) = target.cloned() {
            self.activate(&t);
        }
    }

    pub fn show_recents(&mut self) {
        if self.nav.state == State::Recents {
            if self.fire(Ev::Close) {
                self.stage_close(None);
            }
            return;
        }
        self.snapshot_front();
        if !self.fire(Ev::ShowRecents) {
            return;
        }
        self.kbd_hide();
        self.stage_open_recents();
    }

    pub fn clear_recents(&mut self) {
        for h in self.ordered() {
            self.close_window(&h);
        }
        self.ghosts.clear();
        self.recents_emptied();
    }

    pub fn recents_emptied(&mut self) {
        if self.fire(Ev::Cleared) {
            self.stage_close(None);
        }
    }
}
