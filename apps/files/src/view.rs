//! The window shows what the [`Browser`] holds.
use crate::browse::Browser;
use crate::{text, FileRow, Files, FilesWindow, Kind};
use std::rc::Rc;
use taunus_app::{t, tn, ComponentHandle, ModelRc, VecModel};
use taunus_fs::chooser::Mode;

pub fn render(ui: &FilesWindow, b: &Browser) {
    let f = ui.global::<Files>();
    header(&f, b);
    f.set_rows(ModelRc::from(Rc::new(VecModel::from(rows(b)))));
    f.set_more(b.entries.len().saturating_sub(b.shown) as i32);
    selection_and_clipboard(&f, b);
}

/// What kind of window it is, its title and where it is.
fn header(f: &Files, b: &Browser) {
    let kind = match b.mode() {
        None => Kind::Manage,
        Some(Mode::Open) => Kind::Open,
        Some(Mode::OpenMany) => Kind::OpenMany,
        Some(Mode::Folder) => Kind::Folder,
        Some(Mode::Save) => Kind::Save,
    };
    f.set_kind(kind);
    let here = match b.dir.file_name() {
        Some(n) if b.can_up() => n.to_string_lossy().into_owned(),
        _ => t!("files.home"),
    };
    let below =
        b.dir.strip_prefix(b.root.path()).unwrap_or(&b.dir).to_string_lossy().replace('/', " › ");
    let path = if b.can_up() { format!("{} › {below}", t!("files.home")) } else { String::new() };
    match &b.request {
        None => {
            f.set_title(here.into());
            f.set_path(path.into());
        }
        Some(r) => {
            let title = r.title.clone().unwrap_or_else(|| match r.mode {
                Mode::Open => t!("files.pick-open"),
                Mode::OpenMany => t!("files.pick-open-many"),
                Mode::Folder => t!("files.pick-folder"),
                Mode::Save => t!("files.pick-save"),
            });
            f.set_title(title.into());
            f.set_path(if b.can_up() { path } else { here }.into());
        }
    }
    f.set_can_up(b.can_up());
}

fn rows(b: &Browser) -> Vec<FileRow> {
    b.entries
        .iter()
        .take(b.shown)
        .map(|e| FileRow {
            name: e.name.as_str().into(),
            detail: text::detail(e).into(),
            dir: e.dir,
            checked: b.selected.contains(&e.path),
            enabled: e.dir
                || match b.mode() {
                    Some(Mode::Folder) => false,
                    Some(_) => !e.closed,
                    None => true,
                },
        })
        .collect()
}

/// The bars below the list.
fn selection_and_clipboard(f: &Files, b: &Browser) {
    f.set_selecting(b.selecting);
    f.set_selected(b.selected.len() as i32);
    f.set_selected_text(match b.mode() {
        Some(Mode::OpenMany) if b.selected.is_empty() => t!("files.open").into(),
        Some(Mode::OpenMany) => tn!("files.open-n", b.selected.len()).into(),
        _ => text::selected(b.selected.len()).into(),
    });
    let paste = b.clipboard.as_ref().map(|c| {
        if c.moves {
            tn!("files.to-move", c.paths.len())
        } else {
            tn!("files.to-copy", c.paths.len())
        }
    });
    f.set_paste_text(paste.unwrap_or_default().into());
    f.set_paste_moves(b.clipboard.as_ref().is_some_and(|c| c.moves));
}
