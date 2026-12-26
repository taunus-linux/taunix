//! The ringtones the pages offer (taunus-ringtones).
use crate::{AlarmWindow, Clock, RingtoneItem};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use taunus_ringtones::Ringtone;

/// What a saved id shows as; one that is gone rings as the built-in ringtone and says so.
fn name(all: &[Ringtone], id: &str) -> String {
    all.iter().find(|r| r.id == id).cloned().unwrap_or_else(Ringtone::builtin).name
}

/// Read the ringtones (they come with the system: once is enough) and hand them to the window.
pub fn connect(ui: &AlarmWindow) {
    let all = taunus_ringtones::all();
    let c = ui.global::<Clock>();
    let items: Vec<RingtoneItem> = all
        .iter()
        .map(|r| RingtoneItem {
            id: r.id.as_str().into(),
            name: r.name.as_str().into(),
            artist: r.artist.as_str().into(),
        })
        .collect();
    c.set_ringtones(ModelRc::new(VecModel::from(items)));
    c.on_ringtone_name(move |id: SharedString| name(&all, &id).into());
}
