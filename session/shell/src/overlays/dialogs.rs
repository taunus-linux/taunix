//! Questions over everything: one at a time, the rest queue.
use super::{Ask, Dialogs};
use crate::{with, Shell};
use slint::{ComponentHandle, VecModel};
use std::rc::Rc;
use std::time::Duration;
use taunus_i18n::t;

impl Dialogs {
    /// A restart/power off question is up or waiting: one is enough.
    pub fn has_power(&self) -> bool {
        self.current.iter().map(|c| &c.0).chain(&self.queue).any(|a| matches!(a, Ask::Power { .. }))
    }
}

/// The update's progress, written by taunus-flash while it checks the image: "percent" in
/// /run/taunus-update-progress.
fn update_progress() -> Option<f32> {
    let v: f32 =
        std::fs::read_to_string("/run/taunus-update-progress").ok()?.trim().parse().ok()?;
    Some((v / 100.0).clamp(0.0, 1.0))
}

impl Shell {
    // ---- dialogs: one at a time, the rest queue
    pub fn ask(&mut self, a: Ask) {
        self.dialogs.queue.push(a);
        if self.dialogs.current.is_none() {
            self.dialog_next();
        }
    }

    pub(super) fn dialog_next(&mut self) {
        if self.dialogs.queue.is_empty() {
            let _ = self.w.dialog.hide();
            crate::keys::keys_soon();
            return;
        }
        let a = self.dialogs.queue.remove(0);
        let (title, body, buttons, values, timeout) = self.dialog_content(&a);
        self.dialogs.serial += 1;
        let serial = self.dialogs.serial;
        // a phone's held keys do not reach these questions (companion/input.rs)
        if matches!(
            a,
            Ask::DeveloperRoot | Ask::RootBoot | Ask::RootPick { .. } | Ask::TdtAuth { .. }
        ) {
            self.companion_release();
        }
        let ui = &self.w.dialog;
        ui.set_sharing(matches!(a, Ask::Share(_)));
        if let Ask::Share(transfer) = &a {
            let transfer = transfer.clone();
            self.share_redraw(&transfer);
        }
        let ui = &self.w.dialog;
        ui.set_dtitle(title.into());
        ui.set_body(body.into());
        // only the update has a progress bar
        self.dialogs.progress_timer = None;
        ui.set_progress(-1.0);
        if matches!(a, Ask::Update { .. }) {
            ui.set_progress(0.0);
            ui.set_progress_text(t!("dialog.checking-update").into());
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, Duration::from_millis(700), || {
                with(|sh| {
                    let ui = &sh.w.dialog;
                    if let Some(p) = update_progress() {
                        ui.set_progress(p);
                        ui.set_progress_text(
                            t!("dialog.checking-update-percent", (p * 100.0).round() as i32).into(),
                        );
                    }
                });
            });
            self.dialogs.progress_timer = Some(t);
        }
        ui.set_buttons(Rc::new(VecModel::from(buttons)).into());
        self.dialogs.current = Some((a, values, serial));
        let was = ui.window().is_visible();
        let _ = ui.show();
        crate::keys::keys_soon();
        if !was {
            // lock screen (if locked) and system bar stay above
            slint::Timer::single_shot(Duration::from_millis(60), || {
                with(|sh| sh.raise_overlays());
            });
        }
        if let Some(secs) = timeout {
            slint::Timer::single_shot(Duration::from_secs(secs), move || {
                with(|sh| {
                    if sh.dialogs.current.as_ref().is_some_and(|c| c.2 == serial) {
                        sh.dialog_answer(None);
                    }
                });
            });
        }
    }

    pub fn dialog_shows(&self, is: impl Fn(&Ask) -> bool) -> bool {
        self.dialogs.current.as_ref().is_some_and(|c| is(&c.0))
    }

    pub fn dialog_queued(&self, is: impl Fn(&Ask) -> bool) -> bool {
        self.dialogs.queue.iter().any(is)
    }

    /// What the dialog on screen shows has changed.
    pub fn dialog_redraw(&mut self) {
        if let Some((ask, ..)) = self.dialogs.current.take() {
            self.dialogs.queue.insert(0, ask);
            self.dialog_next();
        }
    }

    /// Take back questions that no longer need an answer.
    pub fn drop_dialogs(&mut self, gone: impl Fn(&Ask) -> bool) {
        self.dialogs.queue.retain(|a| !gone(a));
        if self.dialogs.current.as_ref().is_some_and(|c| gone(&c.0)) {
            self.dialogs.current = None;
            self.dialog_next();
        }
    }
}
