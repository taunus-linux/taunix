//! The installed apps: the home grid, how a window's app looks, and opening one.
use crate::*;

impl Shell {
    // ---- apps
    pub fn app_for(&self, app_id: &str) -> Option<&apps::App> {
        self.apps.iter().find(|a| a.matches(app_id))
    }

    /// Icon of a window's app (cached), and its display name.
    pub fn app_look(&mut self, app_id: &str) -> (slint::Image, String) {
        let ic = self.w.stage.global::<Icon>();
        if app_id == taunus_core::SETTINGS_APP_ID {
            return (ic.get_settings(), t!("shell.settings"));
        }
        if app_id == taunus_core::SETUP_APP_ID {
            return (ic.get_tune(), t!("shell.setup"));
        }
        let app = self.app_for(app_id).cloned();
        let name = app.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| {
            if app_id.is_empty() {
                t!("shell.app")
            } else {
                app_id.into()
            }
        });
        let img = app.and_then(|a| {
            let icon = a.icon.clone()?;
            self.icons
                .entry(icon.clone())
                .or_insert_with(|| {
                    apps::icon_path(&icon, 128, ICON_THEMES)
                        .and_then(|p| slint::Image::load_from_path(&p).ok())
                })
                .clone()
        });
        (img.unwrap_or_else(|| ic.get_apps()), name)
    }

    pub(super) fn open_app_id(&mut self, id: &str) {
        self.open_app_from(id, None);
    }

    /// Open an app; `from` = where its icon is on the home screen (x, y, has an icon of its own):
    /// it opens out of it.
    pub(super) fn open_app_from(&mut self, id: &str, from: Option<(f32, f32, bool)>) {
        let Some(app) =
            self.apps.iter().find(|a| a.id == id || a.id == format!("{id}.desktop")).cloned()
        else {
            eprintln!("taunus-shell: open {id}: no such app");
            return;
        };
        if !matches!(self.nav.state, State::Home | State::App) {
            return;
        }
        if !self.applock_allows(&app.id, applock::Pending::Open(id.to_string())) {
            return;
        }
        if let Some((x, y, has_icon)) = from {
            if self.nav.state == State::Home {
                self.launch_begin(&app, x, y, has_icon);
            }
        }
        let running = self.ordered().into_iter().find(|h| app.matches(&self.tops[h].app_id));
        if let Some(h) = running {
            self.activate(&h);
            return;
        }
        // ended in the background (still in Recents): it comes back as it was
        let restore = self.ghosts.iter().any(|g| app.matches(&g.app_id));
        self.start_app(&app.id, restore);
    }

    /// The gear on the home screen: Settings opens out of it.
    pub(super) fn open_settings_from(&mut self, from: Option<(f32, f32)>) {
        if let Some((x, y)) = from {
            if self.nav.state == State::Home {
                // the gear is a 56 px button with a 28 px symbol
                self.launch_begin_sized(&apps::settings_app(), x, y, false, 56.0, 28.0);
            }
        }
        self.open_settings("");
    }

    /// Settings is an app of its own (taunus-settings, no desktop entry): raise it or start it.
    pub(super) fn open_settings(&mut self, page: &str) {
        let h = self
            .ordered()
            .into_iter()
            .find(|h| self.tops[h].app_id == taunus_core::SETTINGS_APP_ID);
        if let Some(h) = &h {
            self.activate(h);
        }
        if h.is_none() || !page.is_empty() {
            let sock = self.proto.as_ref().and_then(|p| p.sandbox.clone());
            let mut env: Vec<(&str, &str)> = Vec::new();
            if let Some(s) = &sock {
                env.push(("WAYLAND_DISPLAY", s));
            }
            let mut argv = vec!["/usr/local/bin/taunus-settings"];
            if !page.is_empty() {
                argv.push(page);
            }
            if let Err(e) = spawn_env(&argv, &env) {
                eprintln!("taunus-shell: settings: {e}");
            }
        }
    }
}

// ------------------------------------------------------------------ background work

/// Scan .desktop files and icons off the UI thread, then fill the grid.
pub(super) fn load_apps() {
    std::thread::spawn(move || {
        let enabled = Settings::load().launcher_apps();
        let mut list: Vec<apps::App> =
            apps::all().into_iter().filter(|a| a.in_launcher(&enabled)).collect();
        list.sort_by_key(|a| a.name.to_lowercase());
        let icons: Vec<Option<std::path::PathBuf>> = list
            .iter()
            .map(|a| a.icon.as_deref().and_then(|i| apps::icon_path(i, 96, ICON_THEMES)))
            .collect();
        let all = apps::all();
        let _ = slint::invoke_from_event_loop(move || {
            with(|sh| {
                sh.apps = all;
                let model = sh.w.home.get_apps();
                let same = model.row_count() == list.len()
                    && list.iter().enumerate().all(|(i, a)| {
                        model.row_data(i).is_some_and(|e| e.id == a.id && e.name == a.name)
                    });
                if same {
                    return;
                }
                let entries: Vec<AppEntry> = list
                    .iter()
                    .zip(icons)
                    .map(|(a, icon)| {
                        let img = icon.and_then(|p| slint::Image::load_from_path(&p).ok());
                        AppEntry {
                            id: a.id.clone().into(),
                            name: a.name.clone().into(),
                            has_icon: img.is_some(),
                            icon: img.unwrap_or_default(),
                        }
                    })
                    .collect();
                sh.w.home.set_apps(Rc::new(VecModel::from(entries)).into());
            });
        });
    });
}
