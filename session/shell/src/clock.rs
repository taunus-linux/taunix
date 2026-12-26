//! The time and date on home, lock screen and the always-on display.
use crate::look::follow_backgrounds;
use crate::*;
use taunus_core::time::strftime;

/// Clock on home and lock screen: now and at the start of every minute.
pub(super) fn clock_tick() {
    with(|sh| {
        let (t, d) = (strftime("%H:%M"), strftime("%A, %-d %B"));
        sh.w.home.set_time(t.clone().into());
        sh.w.home.set_date(d.clone().into());
        sh.w.ring.set_time(t.clone().into());
        sh.w.aod.set_time(t.clone().into());
        sh.w.aod.set_date(d.clone().into());
        sh.aod_minute();
        sh.aod_schedule();
        follow_backgrounds();
        sh.w.lock.set_time(t.into());
        sh.w.lock.set_date(d.into());
    });
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let wait = Duration::from_millis(60_000 - (now.as_millis() % 60_000) as u64 + 50);
    slint::Timer::single_shot(wait, clock_tick);
}
