use super::*;

#[test]
fn next_alarm_times() {
    let now = local_at(now_ms(), 0, 12, 0);
    let a = Alarm { id: 1, hour: 13, minute: 30, on: true, ..Default::default() };
    assert_eq!(a.next(now), Some(local_at(now, 0, 13, 30)));
    let a = Alarm { hour: 11, ..a };
    assert_eq!(a.next(now), Some(local_at(now, 1, 11, 30)));
    // only on the weekday after tomorrow
    let mut days = [false; 7];
    days[weekday(local_at(now, 2, 12, 0))] = true;
    let a = Alarm { days, ..a };
    assert_eq!(a.next(now), Some(local_at(now, 2, 11, 30)));
    assert_eq!(Alarm { on: false, ..a.clone() }.next(now), None);
    assert_eq!(a.days_text().len(), 3);
}

#[test]
fn timer_and_stopwatch() {
    let t = Timer { total_ms: 60_000, end_ms: Some(1_000_000), left_ms: 0 };
    assert_eq!(t.left(970_000), 30_000);
    assert_eq!(t.left(2_000_000), 0);
    let s = Stopwatch { since_ms: Some(1000), acc_ms: 500, laps: vec![] };
    assert_eq!(s.elapsed(3000), 2500);
    let c = Clock {
        timer: Some(t),
        snoozed: vec![Snoozed { label: "x".into(), at_ms: 900_000, ringtone: "s.ogg".into() }],
        timer_ringtone: "t.ogg".into(),
        ..Default::default()
    };
    assert_eq!(c.next_due(0).map(|d| (d.at_ms, d.kind)), Some((900_000, "alarm")));
    assert_eq!(c.due(0, 950_000).len(), 1);
    let tones: Vec<_> = c.due(0, 1_000_000).into_iter().map(|d| (d.kind, d.ringtone)).collect();
    assert_eq!(tones, [("alarm", "s.ogg".to_string()), ("timer", "t.ogg".to_string())]);
}

#[test]
fn alarms_of_the_same_minute_all_ring_once() {
    let noon = local_at(now_ms(), 0, 12, 0);
    let a = Alarm { id: 1, hour: 12, minute: 0, on: true, ..Default::default() };
    let c = Clock { alarms: vec![a.clone(), Alarm { id: 2, ..a }], ..Default::default() };
    // woken a little late: both are due
    let due = c.due(noon - 20_000, noon + 5);
    assert_eq!(due.iter().map(|d| d.id).collect::<Vec<_>>(), vec![Some(1), Some(2)]);
    // and not again
    assert!(c.due(noon + 5, noon + 60_000).is_empty());
    // missed while off (checked from the start): not rung
    assert!(c.due(noon + 1000, noon + 2000).is_empty());
    assert_eq!(until_text(5 * 3_600_000 + 12 * 60_000), "in 5 h 12 min");
    assert_eq!(until_text(30_000), "in less than a minute");
}
