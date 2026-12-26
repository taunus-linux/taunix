//! The apps' windows as the compositor reports them, and what follows from a change.
use crate::*;

impl Shell {
    // ---- windows of apps
    /// Open windows, most recently used first (shell surfaces left out).
    pub fn ordered(&self) -> Vec<ObjectId> {
        let mut v: Vec<&Top> = self
            .tops
            .values()
            .filter(|t| !taunus_core::IGNORED_APP_IDS.contains(&t.app_id.as_str()))
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.order));
        v.into_iter().map(|t| t.handle.id()).collect()
    }

    /// The app on screen right now (None on the home screen).
    pub fn front(&self) -> Option<ObjectId> {
        let first = self.ordered().into_iter().next()?;
        (!self.tops[&first].minimized()).then_some(first)
    }

    pub fn activate(&self, id: &ObjectId) {
        if let (Some(p), Some(t)) = (&self.proto, self.tops.get(id)) {
            p.activate(&t.handle);
        }
    }

    pub fn close_window(&self, id: &ObjectId) {
        if let (Some(p), Some(t)) = (&self.proto, self.tops.get(id)) {
            p.close(&t.handle);
        }
    }

    pub(super) fn minimize_all(&self) {
        if let Some(p) = &self.proto {
            for id in self.ordered() {
                p.minimize(&self.tops[&id].handle);
            }
            p.flush();
        }
    }

    pub(super) fn on_proto(&mut self, ev: proto::Event) {
        match ev {
            proto::Event::Window { handle, title, app_id, states } => {
                let id = handle.id();
                let activated = states.contains(&proto::ACTIVATED);
                let was = self.tops.get(&id).map(|t| t.states.contains(&proto::ACTIVATED));
                if activated && was != Some(true) {
                    self.counter += 1;
                }
                let order = if activated && was != Some(true) {
                    self.counter
                } else {
                    self.tops.get(&id).map(|t| t.order).unwrap_or_else(|| {
                        self.counter += 1;
                        self.counter
                    })
                };
                let new = !self.tops.contains_key(&id);
                if new {
                    self.forget_ghost_of(&app_id);
                }
                let minimized = states.contains(&proto::MINIMIZED);
                self.tops.insert(id, Top { handle, title, app_id, states, order });
                self.toplevels_changed();
                // a locked app coming to the front is covered at once, not after the window list
                // settled
                if activated && !minimized {
                    self.applock_check();
                }
            }
            proto::Event::Closed(h) => {
                let id = h.id();
                self.tops.remove(&id);
                self.thumbs.remove(&id);
                self.ending.remove(&id);
                self.bg_since.remove(&id);
                self.toplevels_changed();
            }
            proto::Event::TextInput(on) => {
                self.companion_text_input(on);
                self.kbd_follow_text_input(on);
            }
            proto::Event::Field(f) => self.companion_field(f),
            proto::Event::GrabKey { code, pressed } => self.osk_grab_key(code, pressed),
        }
    }

    /// The window list changed: Recents follows now, HOME/APP once the list settled.
    pub(super) fn toplevels_changed(&mut self) {
        self.stage_sync();
        self.reconcile = Some(slint::Timer::default());
        if let Some(t) = &self.reconcile {
            t.start(slint::TimerMode::SingleShot, Duration::from_millis(120), || {
                with(|sh| sh.reconcile());
            });
        }
    }

    pub(super) fn reconcile(&mut self) {
        if Instant::now() < self.quiet_until {
            let t = slint::Timer::default();
            t.start(slint::TimerMode::SingleShot, Duration::from_millis(150), || {
                with(|sh| sh.reconcile());
            });
            self.reconcile = Some(t);
            return;
        }
        let shown = self.front().is_some();
        self.fire(if shown { Ev::AppShown } else { Ev::AppGone });
        self.update_chrome();
        self.applock_check();
        self.companion_front(false);
    }

    /// The pill stays up everywhere except in Setup or when the Home button in the system bar
    /// replaces it.
    pub fn update_chrome(&mut self) {
        let off = self.in_setup() || self.privacy.home_btn;
        if off != self.pill_off {
            self.pill_off = off;
            self.w.pill.set_off(off);
            self.apply_pill_input();
        }
        self.refresh_backdrop();
    }

    /// Setup is running: it has to be finished (or left through its own buttons), no way home.
    pub fn in_setup(&self) -> bool {
        self.tops.values().any(|t| t.app_id == taunus_core::SETUP_APP_ID)
    }

    pub fn apply_pill_input(&self) {
        if self.pill_off {
            input(self.w.pill.window(), Some(&[]));
        } else {
            input(self.w.pill.window(), None);
        }
    }
}
