//! What the shell does with a share: when its card is up and what its buttons do. The shares are
//! kept in `Dialogs::shares`; `Ask::Share` only names one, so a card that was put away can come
//! back with the result.
use super::bus::{call, Call};
use super::card::{Phase, Share};
use crate::overlays::Ask;
use crate::{with, Shell};
use taunus_fs::chooser::{Mode, Request};
use zbus::zvariant::OwnedObjectPath;

impl Shell {
    pub fn share(&self, transfer: &OwnedObjectPath) -> Option<&Share> {
        self.dialogs.shares.iter().find(|s| s.transfer == *transfer)
    }

    fn share_mut(&mut self, transfer: &OwnedObjectPath) -> Option<&mut Share> {
        self.dialogs.shares.iter_mut().find(|s| s.transfer == *transfer)
    }

    /// Take the card away and forget the share.
    fn share_forget(&mut self, transfer: &OwnedObjectPath) {
        self.drop_dialogs(|a| matches!(a, Ask::Share(t) if t == transfer));
        self.dialogs.shares.retain(|s| s.transfer != *transfer);
    }

    pub fn share_new(&mut self, share: Share) {
        let transfer = share.transfer.clone();
        self.dialogs.shares.push(share);
        self.screen_on();
        self.ask(Ask::Share(transfer));
    }

    /// `ldropd` got further. None: it ended on purpose here, so there is nothing to tell.
    pub fn share_changed(&mut self, transfer: &OwnedObjectPath, phase: Option<Phase>) {
        let Some(phase) = phase else { return self.share_forget(transfer) };
        let Some(share) = self.share_mut(transfer) else { return };
        // accepted here, `ldropd` has not caught up yet
        if phase == Phase::Asking || share.phase == phase {
            return;
        }
        let progress =
            matches!((&share.phase, &phase), (Phase::Receiving { .. }, Phase::Receiving { .. }));
        let ended = matches!(phase, Phase::Saved | Phase::Failed(_));
        share.phase = phase;
        if self.dialog_shows(|a| matches!(a, Ask::Share(t) if t == transfer)) {
            if progress {
                self.share_redraw(transfer);
            } else {
                self.dialog_redraw();
            }
        } else if ended && !self.dialog_queued(|a| matches!(a, Ask::Share(t) if t == transfer)) {
            // put away with Hide (or while choosing a folder): back to say how it ended
            self.ask(Ask::Share(transfer.clone()));
        }
    }

    pub fn share_redraw(&mut self, transfer: &OwnedObjectPath) {
        if let Some(view) = self.share(transfer).map(Share::view) {
            self.w.dialog.set_share(view);
        }
    }

    /// A button of the card; `choice` as the buttons in `Ask::Share` give it.
    pub fn share_answered(&mut self, transfer: OwnedObjectPath, choice: Option<bool>) {
        let Some(share) = self.share_mut(&transfer) else { return };
        match (&share.phase, choice) {
            (Phase::Asking, Some(true)) => {
                share.phase = Phase::Receiving { done: 0 };
                let folder = share.folder.clone();
                self.ask(Ask::Share(transfer.clone()));
                call(transfer, Call::Accept(folder));
            }
            (Phase::Asking, Some(false)) => self.share_folder(transfer),
            (Phase::Asking, None) => {
                call(transfer.clone(), Call::Reject);
                self.share_forget(&transfer);
            }
            (Phase::Receiving { .. }, Some(false)) => {
                call(transfer.clone(), Call::Cancel);
                self.share_forget(&transfer);
            }
            // Hide: it goes on, and share_changed brings the card back
            (Phase::Receiving { .. }, _) => {}
            (Phase::Saved, Some(true)) => {
                let folder = share.folder.clone();
                self.share_forget(&transfer);
                self.open_folder(&folder);
            }
            (Phase::Saved | Phase::Failed(_), _) => self.share_forget(&transfer),
        }
    }

    /// Files, at this folder: the one that runs, else a new one.
    fn open_folder(&mut self, folder: &std::path::Path) {
        const FILES: &str = "org.taunus.Files";
        if taunus_fs::open::hand(folder) {
            let window = self.ordered().into_iter().find(|h| self.tops[h].app_id == FILES);
            if let Some(h) = window {
                self.activate(&h);
            }
            return;
        }
        let sandbox = self.proto.as_ref().and_then(|p| p.sandbox.clone());
        let env: Vec<(&str, &str)> =
            sandbox.iter().map(|s| ("WAYLAND_DISPLAY", s.as_str())).collect();
        let argv = ["/usr/local/bin/taunus-files", &folder.to_string_lossy()];
        if let Err(e) = crate::spawn_env(&argv, &env) {
            eprintln!("taunus-shell: files: {e}");
        }
    }

    /// The file chooser, then the question again with what was chosen.
    fn share_folder(&mut self, transfer: OwnedObjectPath) {
        let Some(start) = self.share(&transfer).map(|s| s.folder.clone()) else { return };
        let sandbox = self.proto.as_ref().and_then(|p| p.sandbox.clone());
        std::thread::spawn(move || {
            let request = Request { mode: Mode::Folder, start: Some(start), ..Default::default() };
            let env: Vec<(&str, &str)> =
                sandbox.iter().map(|s| ("WAYLAND_DISPLAY", s.as_str())).collect();
            let chosen = taunus_fs::chooser::choose_with(&request, &env).unwrap_or_else(|e| {
                eprintln!("taunus-shell: quick share folder: {e}");
                None
            });
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| {
                    // the phone may have given up meanwhile: then its card is up already
                    let Some(share) = sh.share_mut(&transfer).filter(|s| s.phase == Phase::Asking)
                    else {
                        return;
                    };
                    if let Some(folder) = chosen.and_then(|paths| paths.into_iter().next()) {
                        share.folder = folder;
                    }
                    sh.ask(Ask::Share(transfer));
                });
            });
        });
    }
}
