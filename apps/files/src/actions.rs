//! Changing files: the questions first, then the work.
use crate::control::Control;
use crate::jobs::{self, Work};
use crate::view::render;
use crate::{text, Ask, Files, FilesWindow};
use std::path::PathBuf;
use taunus_app::{t, tn, ComponentHandle};
use taunus_fs::{Error, OnClash};

/// What the open dialog is about.
pub enum Pending {
    None,
    NewFolder,
    Rename(PathBuf),
    Delete(Vec<PathBuf>),
    /// the clipboard waits for the answer about taken names
    Paste,
    /// save as: replace this file; the second is what then happens with it
    Replace(PathBuf, fn(&mut Control, PathBuf)),
}

fn ask(ui: &FilesWindow, kind: Ask, title: String, body: String) {
    let f = ui.global::<Files>();
    f.set_ask_title(title.into());
    f.set_ask_text(body.into());
    f.set_ask(kind);
}

fn close(ui: &FilesWindow, c: &mut Control) {
    c.pending = Pending::None;
    ui.global::<Files>().set_ask(Ask::None);
}

pub fn show_error(ui: &FilesWindow, c: &mut Control, e: &Error) {
    c.pending = Pending::None;
    ask(ui, Ask::Error, t!("files.failed"), text::error(e));
}

pub fn ask_new_folder(ui: &FilesWindow, c: &mut Control) {
    c.pending = Pending::NewFolder;
    ui.global::<Files>().set_input("".into());
    ask(ui, Ask::NewFolder, t!("files.new-folder"), String::new());
}

pub fn ask_rename(ui: &FilesWindow, c: &mut Control) {
    let Some(item) = c.browser.selected.iter().next().cloned() else { return };
    ui.global::<Files>()
        .set_input(item.file_name().unwrap_or_default().to_string_lossy().into_owned().into());
    c.pending = Pending::Rename(item);
    ask(ui, Ask::Rename, t!("files.rename"), String::new());
}

pub fn ask_delete(ui: &FilesWindow, c: &mut Control) {
    let items: Vec<PathBuf> = c.browser.selected.iter().cloned().collect();
    let title = match items.as_slice() {
        [] => return,
        [one] => t!("files.delete-one", one.file_name().unwrap_or_default().to_string_lossy()),
        all => tn!("files.delete-n", all.len()),
    };
    c.pending = Pending::Delete(items);
    ask(ui, Ask::Delete, title, t!("files.delete-text"));
}

pub fn paste(ui: &FilesWindow, c: &mut Control) {
    let Some(clip) = &c.browser.clipboard else { return };
    match taunus_fs::clashes(&c.browser.root, &clip.paths, &c.browser.dir) {
        Err(e) => show_error(ui, c, &e),
        Ok(taken) if taken.is_empty() => start_paste(ui, c, OnClash::Fail),
        Ok(taken) => {
            ui.global::<Files>().set_replaceable(taken.iter().all(|t| t.replaceable));
            c.pending = Pending::Paste;
            ask(
                ui,
                Ask::Clash,
                t!("files.exists-title"),
                tn!("files.clash", taken.len(), taken[0].name),
            );
        }
    }
}

fn start_paste(ui: &FilesWindow, c: &mut Control, on_clash: OnClash) {
    let Some(clip) = c.browser.clipboard.take() else { return };
    let title = if clip.moves { t!("files.moving") } else { t!("files.copying") };
    let work = Work::Transfer {
        sources: clip.paths,
        dest: c.browser.dir.clone(),
        moves: clip.moves,
        on_clash,
    };
    start(ui, c, title, work);
}

fn start(ui: &FilesWindow, c: &mut Control, title: String, work: Work) {
    c.pending = Pending::None;
    let f = ui.global::<Files>();
    f.set_progress(0.0);
    f.set_cancellable(matches!(work, Work::Transfer { .. }));
    ask(ui, Ask::Busy, title, String::new());
    c.job = Some(jobs::start(ui, c.browser.root.clone(), work));
    render(ui, &c.browser);
}

pub fn job_done(ui: &FilesWindow, c: &mut Control) {
    let Some(result) = c.job.as_ref().and_then(|j| j.result()) else { return };
    c.job = None;
    close(ui, c);
    c.browser.refresh();
    render(ui, &c.browser);
    match result {
        Ok(()) | Err(Error::Cancelled) => {}
        Err(e) => show_error(ui, c, &e),
    }
}

/// The main button of the dialog.
pub fn confirm(ui: &FilesWindow, c: &mut Control) {
    let name = ui.global::<Files>().get_input().to_string();
    let b = &mut c.browser;
    let done = match std::mem::replace(&mut c.pending, Pending::None) {
        Pending::NewFolder => taunus_fs::mkdir(&b.root, &b.dir, name.trim()).map(drop),
        Pending::Rename(item) => taunus_fs::rename(&b.root, &item, name.trim()).map(|_| {
            if b.selecting {
                b.toggle_selecting();
            }
        }),
        Pending::Delete(items) => {
            if b.selecting {
                b.toggle_selecting();
            }
            return start(ui, c, t!("files.deleting"), Work::Delete(items));
        }
        Pending::Replace(path, then) => {
            close(ui, c);
            return then(c, path);
        }
        Pending::None | Pending::Paste => return,
    };
    close(ui, c);
    c.browser.refresh();
    render(ui, &c.browser);
    if let Err(e) = done {
        show_error(ui, c, &e);
    }
}

/// The answer about taken names: 0 skip, 1 keep both, 2 replace.
pub fn resolve(ui: &FilesWindow, c: &mut Control, choice: i32) {
    if matches!(c.pending, Pending::Paste) {
        let on_clash = match choice {
            0 => OnClash::Skip,
            2 => OnClash::Replace,
            _ => OnClash::KeepBoth,
        };
        start_paste(ui, c, on_clash);
    }
}

/// Cancel or OK: while work runs it asks the work to stop, which closes the dialog when it has.
pub fn dismiss(ui: &FilesWindow, c: &mut Control) {
    match &c.job {
        Some(job) => job.cancel(),
        None => close(ui, c),
    }
}

/// The chooser's Save: a new name goes at once, an existing file after a question.
pub fn save_as(ui: &FilesWindow, c: &mut Control, then: fn(&mut Control, PathBuf)) {
    let name = ui.global::<Files>().get_name().trim().to_string();
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\0']) || name.len() > 255 {
        return show_error(ui, c, &Error::BadName);
    }
    let path = c.browser.dir.join(&name);
    match path.symlink_metadata() {
        Err(_) => then(c, path),
        // never a folder, and never through a link
        Ok(m) if !m.is_file() => show_error(ui, c, &Error::Exists(name)),
        Ok(_) => {
            c.pending = Pending::Replace(path, then);
            ask(ui, Ask::Replace, t!("files.exists-title"), t!("files.replace-text", name));
        }
    }
}
