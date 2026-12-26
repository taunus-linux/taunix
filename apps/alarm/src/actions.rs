//! What the pages ask for: the editor, and the requests sent to taunus-clockd.
use crate::service::send;
use crate::{view, AlarmWindow, Clock};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use taunus_clockd::Alarm;

fn days_model(days: [bool; 7]) -> ModelRc<bool> {
    ModelRc::new(VecModel::from(days.to_vec()))
}

pub fn connect(ui: &AlarmWindow) {
    let c = ui.global::<Clock>();
    c.on_toggle(|id, on| {
        if let Some(mut a) = view::alarm(id) {
            a.on = on;
            send(serde_json::json!({ "alarm": a }));
        }
    });
    let weak = ui.as_weak();
    c.on_edit(move |id| {
        let ui = weak.unwrap();
        let c = ui.global::<Clock>();
        let a = view::alarm(id).unwrap_or(Alarm { hour: 7, minute: 0, ..Default::default() });
        c.set_edit_hour(a.hour as i32);
        c.set_edit_minute(a.minute as i32);
        c.set_edit_days(days_model(a.days));
        c.set_edit_label(a.label.into());
        c.set_edit_ringtone(a.ringtone.into());
        c.set_picking(false);
        c.set_edit_id(if id > 0 { a.id as i32 } else { 0 });
    });
    let weak = ui.as_weak();
    c.on_toggle_day(move |i| {
        let ui = weak.unwrap();
        let days = ui.global::<Clock>().get_edit_days();
        if let Some(v) = days.row_data(i as usize) {
            days.set_row_data(i as usize, !v);
        }
    });
    let weak = ui.as_weak();
    c.on_save(move || {
        let ui = weak.unwrap();
        let c = ui.global::<Clock>();
        let mut days = [false; 7];
        for (i, d) in c.get_edit_days().iter().enumerate().take(7) {
            days[i] = d;
        }
        let a = Alarm {
            id: c.get_edit_id().max(0) as u64,
            hour: c.get_edit_hour() as u32,
            minute: c.get_edit_minute() as u32,
            days,
            label: c.get_edit_label().trim().to_string(),
            ringtone: c.get_edit_ringtone().into(),
            on: true,
        };
        send(serde_json::json!({ "alarm": a }));
        c.set_edit_id(-1);
    });
    let weak = ui.as_weak();
    c.on_delete(move || {
        let ui = weak.unwrap();
        let c = ui.global::<Clock>();
        send(serde_json::json!({ "delete": c.get_edit_id() }));
        c.set_edit_id(-1);
    });
    c.on_timer(|what: SharedString, ms| {
        send(serde_json::json!({ "timer": what.as_str(), "ms": ms }))
    });
    c.on_stopwatch(|what: SharedString| send(serde_json::json!({ "stopwatch": what.as_str() })));
    c.on_set_timer_ringtone(|id: SharedString| {
        send(serde_json::json!({ "timer_ringtone": id.as_str() }))
    });
}
