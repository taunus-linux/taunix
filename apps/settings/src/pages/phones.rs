//! Phones: the companion app's phones and guests, from taunus-linkd, and whether phones may connect
//! at all.
use crate::{worker, Backend, PhoneRow, SettingsWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::rc::Rc;
use taunus_companion_ipc::{AdminState, ClientKind, FromLink, ToLink};
use taunus_companion_proto::api::Phone;
use taunus_companion_proto::Role;
use taunus_i18n::t;

/// Ask linkd (None: it is not there).
fn ask(m: ToLink) -> Option<AdminState> {
    let (tx, rx) = taunus_companion_ipc::connect(ClientKind::Settings).ok()?;
    tx.send(&m).ok()?;
    for answer in rx {
        if let FromLink::Admin(state) = answer {
            return Some(state);
        }
    }
    None
}

fn line(p: &Phone) -> String {
    match (p.role, p.connected) {
        (Role::Guest, true) => t!("phones.guest-connected"),
        (Role::Guest, false) => t!("phones.guest"),
        (_, true) => t!("phones.connected"),
        (_, false) => t!("phones.away"),
    }
}

fn show(ui: &SettingsWindow, state: Option<AdminState>) {
    let b = ui.global::<Backend>();
    b.set_phones_available(state.is_some());
    let Some(state) = state else { return };
    b.set_phone_access(state.access);
    let rows: Vec<PhoneRow> = state
        .phones
        .iter()
        .map(|p| PhoneRow {
            id: p.id.as_str().into(),
            name: p.name.as_str().into(),
            line: line(p).into(),
        })
        .collect();
    b.set_phone_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn run(ui: &SettingsWindow, m: ToLink) {
    let weak = ui.as_weak();
    worker::spawn(move || {
        let state = ask(m);
        let _ = weak.upgrade_in_event_loop(move |ui| show(&ui, state));
    });
}

pub fn refresh(ui: &SettingsWindow) {
    run(ui, ToLink::Admin);
}

pub fn connect(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    b.on_phone_remove(move |id| {
        if let Some(ui) = weak.upgrade() {
            run(&ui, ToLink::RemovePhone(id.into()));
        }
    });
    let weak = ui.as_weak();
    b.on_set_phone_access(move |on| {
        if let Some(ui) = weak.upgrade() {
            run(&ui, ToLink::PhoneAccess(on));
        }
    });
}
