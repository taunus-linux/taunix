//! The state from taunus-clockd, kept and shown in the window.
use crate::format::{hhmm, hms, next_text, stopwatch_text};
use crate::{AlarmItem, AlarmWindow, Clock, Lap};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use taunus_clockd::{now_ms, Alarm, Clock as Model_};
use taunus_i18n::t;

thread_local! {
    static CLOCK: RefCell<Model_> = RefCell::new(Model_::default());
}

/// The alarm with this id in the last state.
pub fn alarm(id: i32) -> Option<Alarm> {
    CLOCK.with(|m| m.borrow().alarms.iter().find(|a| a.id == id as u64).cloned())
}

/// Everything time-dependent on screen (called on updates and by the ticker).
pub fn refresh(ui: &AlarmWindow) {
    let c = ui.global::<Clock>();
    let now = now_ms();
    CLOCK.with(|m| {
        let m = m.borrow();
        c.set_next(next_text(&m, now).into());
        match &m.timer {
            Some(t) => {
                let left = t.left(now);
                c.set_timer_state(if t.end_ms.is_some() { "running" } else { "paused" }.into());
                c.set_timer_left(hms(left).into());
                c.set_timer_progress(if t.total_ms > 0 {
                    1.0 - left as f32 / t.total_ms as f32
                } else {
                    0.0
                });
                c.set_timer_ends(
                    match t.end_ms {
                        Some(e) => {
                            let (h, mi, _) = taunus_clockd::hm(e);
                            t!("alarm.rings-at", hhmm(h, mi))
                        }
                        None => t!("alarm.paused"),
                    }
                    .into(),
                );
                c.set_timer_summary(
                    if t.end_ms.is_none() {
                        t!("alarm.paused-summary", hms(left))
                    } else {
                        hms(left)
                    }
                    .into(),
                );
            }
            None => {
                c.set_timer_state("idle".into());
                c.set_timer_summary("".into());
            }
        }
        let sw = &m.stopwatch;
        let e = sw.elapsed(now);
        c.set_sw_running(sw.since_ms.is_some());
        c.set_sw_zero(e == 0 && sw.since_ms.is_none());
        c.set_sw_text(stopwatch_text(e).into());
        c.set_sw_summary(if e == 0 && sw.since_ms.is_none() { "".into() } else { hms(e).into() });
    });
}

/// A new state from the service.
pub fn update(ui: &AlarmWindow, m: Model_) {
    let c = ui.global::<Clock>();
    let items: Vec<AlarmItem> = m
        .alarms
        .iter()
        .map(|a| {
            let mut detail = a.days_text();
            if !a.label.is_empty() {
                detail = format!("{} · {detail}", a.label);
            }
            AlarmItem {
                id: a.id as i32,
                time: hhmm(a.hour, a.minute).into(),
                detail: detail.into(),
                on: a.on,
            }
        })
        .collect();
    c.set_alarms(ModelRc::new(VecModel::from(items)));
    let laps = &m.stopwatch.laps;
    let rows: Vec<Lap> = (0..laps.len())
        .rev()
        .map(|i| Lap {
            name: t!("alarm.lap", i + 1).into(),
            lap: stopwatch_text(laps[i] - if i > 0 { laps[i - 1] } else { 0 }).into(),
            total: stopwatch_text(laps[i]).into(),
        })
        .collect();
    c.set_laps(ModelRc::new(VecModel::from(rows)));
    c.set_timer_ringtone(m.timer_ringtone.as_str().into());
    CLOCK.with(|x| *x.borrow_mut() = m);
    refresh(ui);
}
