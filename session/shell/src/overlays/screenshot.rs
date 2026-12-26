//! Screenshots into ~/Pictures/Screenshots.
use crate::{with, Shell};
use slint::ComponentHandle;
use taunus_i18n::t;
use taunus_nav::State;

impl Shell {
    /// Save a screenshot to ~/Pictures/Screenshots. `app`: only the app that was in front (Recents
    /// covers the screen); otherwise everything on the screen. Not while the device is locked (the
    /// lock screen would be the picture of whatever is behind it, and a locked device gives nothing
    /// away).
    pub fn screenshot(&mut self, app: bool) {
        let ic = self.w.hud.global::<crate::Icon>();
        if self.lock.locked || self.applock.asking() {
            return;
        }
        let ident = if app {
            let id = if self.nav.under == State::App { self.front() } else { None };
            let ident = id
                .filter(|h| !self.applock_hides(&crate::lifecycle::Key::Win(h.clone())))
                .and_then(|h| self.tops.get(&h))
                .and_then(|t| self.proto.as_ref().and_then(|p| p.ident_for(&t.app_id, &t.title)));
            if ident.is_none() {
                self.hud_show(
                    ic.get_screenshot(),
                    &t!("overlays.nothing-capture"),
                    &t!("overlays.open-app-first"),
                    None,
                );
                return;
            }
            ident
        } else {
            None
        };
        let dir = taunus_core::paths::screenshots_dir();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&dir);
            let stem = taunus_core::time::strftime("%Y-%m-%d_%H%M%S");
            let mut path = dir.join(format!("screenshot-{stem}.png"));
            let mut n = 2;
            while path.exists() {
                path = dir.join(format!("screenshot-{stem}-{n}.png"));
                n += 1;
            }
            let mut cmd = std::process::Command::new("grim");
            if let Some(i) = &ident {
                cmd.args(["-T", i]);
            }
            let ok = cmd
                .arg(&path)
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            let name =
                path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| {
                    let ic = sh.w.hud.global::<crate::Icon>();
                    if ok {
                        sh.hud_show(
                            ic.get_screenshot(),
                            &t!("overlays.screenshot-saved"),
                            &name,
                            None,
                        );
                    } else {
                        sh.hud_show(
                            ic.get_screenshot(),
                            &t!("overlays.screenshot-failed"),
                            "",
                            None,
                        );
                    }
                });
            });
        });
    }
}
