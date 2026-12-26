//! Apps live only while they are used: one that has been out of sight for [`BACKGROUND_FOR`] is
//! ended (SIGTERM, then SIGKILL after `lifecycle::GRACE`) unless it plays sound or is marked busy.
//! It stays in Recents as a [`Ghost`] (name, icon, last thumbnail); tapping it starts the app again
//! with `TAUNUS_RESTORE=1`, and native apps come back as they were (taunus_core::lifecycle). The
//! wake word ends every app at once (`end_all`): the voice assistant needs the memory now, so
//! SIGTERM (save your state) is followed by SIGKILL after `lifecycle::ASSISTANT_GRACE` (500 ms).

use crate::{with, Shell};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use taunus_core::lifecycle::{ASSISTANT_GRACE, GRACE, RESTORE_ENV};
use wayland_client::backend::ObjectId;

mod processes;

use processes::{base, descends, find_processes, playing_pids, terminate};

pub const BACKGROUND_FOR: Duration = Duration::from_secs(10);

/// A card in Recents: a window, or an app that was ended in the background.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Win(ObjectId),
    Ghost(u64),
}

pub struct Ghost {
    pub key: u64,
    pub app_id: String,
    pub thumb: Option<slint::Image>,
    pub order: u64,
}

impl Shell {
    /// Recents, most recently used first: windows (not those being ended) and ended apps.
    pub fn recents_order(&self) -> Vec<Key> {
        let mut v: Vec<(u64, Key)> = self
            .ordered()
            .into_iter()
            .filter(|id| !self.ending.contains(id))
            .map(|id| (self.tops[&id].order, Key::Win(id)))
            .chain(self.ghosts.iter().map(|g| (g.order, Key::Ghost(g.key))))
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().map(|(_, k)| k).collect()
    }

    pub fn key_app_id(&self, k: &Key) -> String {
        match k {
            Key::Win(id) => self.tops.get(id).map(|t| t.app_id.clone()).unwrap_or_default(),
            Key::Ghost(g) => self
                .ghosts
                .iter()
                .find(|x| x.key == *g)
                .map(|x| x.app_id.clone())
                .unwrap_or_default(),
        }
    }

    pub fn key_alive(&self, k: &Key) -> bool {
        match k {
            Key::Win(id) => self.tops.contains_key(id) && !self.ending.contains(id),
            Key::Ghost(g) => self.ghosts.iter().any(|x| x.key == *g),
        }
    }

    pub fn key_thumb(&self, k: &Key) -> Option<slint::Image> {
        if self.applock_hides(k) {
            return None;
        }
        match k {
            Key::Win(id) => self.thumbs.get(id).cloned(),
            Key::Ghost(g) => self.ghosts.iter().find(|x| x.key == *g).and_then(|x| x.thumb.clone()),
        }
    }

    /// Tapped in Recents.
    pub fn select_key(&mut self, k: &Key) {
        let app_id = match k {
            Key::Win(id) => self.tops.get(id).map(|t| t.app_id.clone()),
            Key::Ghost(g) => self.ghosts.iter().find(|x| x.key == *g).map(|x| x.app_id.clone()),
        };
        if !self
            .applock_allows(&app_id.unwrap_or_default(), crate::applock::Pending::Select(k.clone()))
        {
            return;
        }
        match k {
            Key::Win(id) => self.activate(id),
            Key::Ghost(g) => {
                let Some(i) = self.ghosts.iter().position(|x| x.key == *g) else { return };
                let ghost = self.ghosts.remove(i);
                self.start_app(&ghost.app_id, true);
            }
        }
    }

    /// Swiped away in Recents.
    pub fn remove_key(&mut self, k: &Key) {
        match k {
            Key::Win(id) => self.close_window(id),
            Key::Ghost(g) => self.ghosts.retain(|x| x.key != *g),
        }
    }

    /// Start an app by window app_id (or desktop id); `restore`: it was ended in the background.
    pub fn start_app(&mut self, app_id: &str, restore: bool) {
        let mut env: Vec<(&str, &str)> = crate::GTK_ENV.to_vec();
        if restore {
            env.push((RESTORE_ENV, "1"));
        }
        let sock = self.proto.as_ref().and_then(|p| p.sandbox.clone());
        let r = if app_id == taunus_core::SETTINGS_APP_ID {
            crate::spawn_env(&["taunus-settings"], &env)
        } else {
            let Some(app) =
                self.apps.iter().find(|a| a.id == app_id).or_else(|| self.app_for(app_id)).cloned()
            else {
                eprintln!("taunus-shell: start {app_id}: no such app");
                return;
            };
            if let Some(s) = &sock {
                env.push(("WAYLAND_DISPLAY", s));
            }
            app.launch(&env)
        };
        match r {
            Ok(pid) => {
                eprintln!(
                    "taunus-shell: started {app_id} (pid {pid}{})",
                    if restore { ", restoring" } else { "" }
                );
                self.launched.insert(app_id.to_lowercase(), pid);
            }
            Err(e) => eprintln!("taunus-shell: starting {app_id}: {e}"),
        }
    }

    /// A window appeared: an ended copy of its app is no longer needed in Recents.
    pub fn forget_ghost_of(&mut self, app_id: &str) {
        let before = self.ghosts.len();
        self.ghosts.retain(|g| !g.app_id.eq_ignore_ascii_case(app_id));
        if self.ghosts.len() != before {
            self.stage_sync();
        }
    }

    /// Once a second: end apps that have been out of sight long enough.
    // an ObjectId hashes by its protocol id, which never changes
    #[allow(clippy::mutable_key_type)]
    pub fn reap(&mut self) {
        let now = Instant::now();
        let front = if self.nav.state == taunus_nav::State::App { self.front() } else { None };
        let live: HashSet<ObjectId> = self.tops.keys().cloned().collect();
        self.bg_since.retain(|id, _| live.contains(id));
        let mut due = Vec::new();
        for id in self.ordered() {
            if Some(&id) == front.as_ref() {
                self.bg_since.remove(&id);
                continue;
            }
            let since = *self.bg_since.entry(id.clone()).or_insert(now);
            if now - since >= BACKGROUND_FOR && !self.ending.contains(&id) {
                due.push(id);
            }
        }
        if due.is_empty() {
            return;
        }
        // plays sound, or marked busy (taunus_core::lifecycle::busy)
        let mut in_use = playing_pids();
        in_use.extend(taunus_core::lifecycle::busy_pids());
        for id in due {
            let app_id = self.tops[&id].app_id.clone();
            if let Some(p) = self.target_of(&app_id) {
                if p.iter().any(|&pid| in_use.iter().any(|&s| descends(s, pid))) {
                    // it is in use; ask again later
                    self.bg_since.insert(id, now);
                    continue;
                }
            }
            self.end_app(&id, "in the background", GRACE);
        }
    }

    /// The wake word: every app goes (they stay in Recents).
    pub fn end_all(&mut self) {
        for id in self.ordered() {
            self.end_app(&id, "for the voice assistant", ASSISTANT_GRACE);
        }
    }

    /// SIGTERM (the app saves its state and exits), SIGKILL for what is left after `grace`.
    pub fn end_app(&mut self, id: &ObjectId, why: &str, grace: Duration) {
        let Some(t) = self.tops.get(id) else { return };
        if t.app_id == taunus_core::SETUP_APP_ID || self.ending.contains(id) {
            return;
        }
        let app_id = t.app_id.clone();
        let target = self.target_of(&app_id);
        eprintln!("taunus-shell: ending {app_id} ({why})");
        self.ending.insert(id.clone());
        self.ghosts.retain(|g| !g.app_id.eq_ignore_ascii_case(&app_id));
        self.ghost_seq += 1;
        self.ghosts.push(Ghost {
            key: self.ghost_seq,
            app_id: app_id.clone(),
            thumb: self.thumbs.get(id).cloned(),
            order: t.order,
        });
        match target {
            Some(t) => {
                std::thread::spawn(move || terminate(t, grace));
            }
            None => {
                // not found among the processes: ask the window to close
                eprintln!("taunus-shell: no process found for {app_id}; closing its window");
                self.close_window(id);
            }
        }
        // still there after the grace period (closing refused, wrong process): back to normal
        let id = id.clone();
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, grace + Duration::from_secs(2), move || {
            with(|sh| {
                if sh.tops.contains_key(&id) && sh.ending.remove(&id) {
                    let app_id = sh.tops[&id].app_id.clone();
                    eprintln!("taunus-shell: {app_id} did not end");
                    sh.ghosts.retain(|g| !g.app_id.eq_ignore_ascii_case(&app_id));
                    sh.bg_since.insert(id.clone(), Instant::now());
                    sh.stage_sync();
                }
            });
        });
        self.lifecycle_timers.push(t);
        self.lifecycle_timers.retain(|t| t.running());
        self.stage_sync();
    }

    /// The processes of an app (to end it).
    fn target_of(&self, app_id: &str) -> Option<Vec<i32>> {
        let app = self.app_for(app_id);
        let mut names: Vec<String> = Vec::new();
        if app_id == taunus_core::SETTINGS_APP_ID {
            names.push("taunus-settings".into());
        }
        if let Some(a) = app {
            if let Some(p) = a.argv().first() {
                names.push(base(p).to_string());
            }
            if let Some(w) = &a.wm_class {
                names.push(w.to_lowercase());
            }
        }
        let last = app_id.rsplit('.').next().unwrap_or(app_id).to_lowercase();
        // our own windows without a launcher entry (the file chooser)
        if app_id.starts_with("org.taunus.") {
            names.push(format!("taunus-{last}"));
        }
        names.push(last);
        let mut pids: Vec<i32> = Vec::new();
        let key = app.map(|a| a.id.to_lowercase()).unwrap_or_else(|| app_id.to_lowercase());
        for k in [key, app_id.to_lowercase()] {
            if let Some(&p) = self.launched.get(&k) {
                if std::path::Path::new(&format!("/proc/{p}")).exists() {
                    pids.push(p as i32);
                }
            }
        }
        pids.extend(find_processes(&names));
        pids.sort();
        pids.dedup();
        // children of a listed process go with it
        let all = pids.clone();
        pids.retain(|&p| !all.iter().any(|&q| q != p && descends(p, q)));
        (!pids.is_empty()).then_some(pids)
    }
}
