//! How times and durations read on screen.
use taunus_clockd::Clock as Model_;
use taunus_i18n::t;

fn day(weekday: usize) -> String {
    match weekday {
        0 => t!("alarm.mon"),
        1 => t!("alarm.tue"),
        2 => t!("alarm.wed"),
        3 => t!("alarm.thu"),
        4 => t!("alarm.fri"),
        5 => t!("alarm.sat"),
        _ => t!("alarm.sun"),
    }
}

pub fn hhmm(h: u32, m: u32) -> String {
    format!("{h:02}:{m:02}")
}

/// 1:02:03 / 02:03
pub fn hms(ms: i64) -> String {
    let s = (ms + 999) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// 02:03.45 (hours in front when needed)
pub fn stopwatch_text(ms: i64) -> String {
    let cs = ms / 10;
    let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{c:02}")
    } else {
        format!("{m:02}:{s:02}.{c:02}")
    }
}

pub fn next_text(c: &Model_, now: i64) -> String {
    match c.next_alarm(now) {
        Some(t) => {
            let (h, m, wd) = taunus_clockd::hm(t);
            let day = if t - now < 24 * 3_600_000 && wd == taunus_clockd::weekday(now) {
                String::new()
            } else {
                format!("{} ", day(wd))
            };
            t!("alarm.next", day, hhmm(h, m), taunus_clockd::until_text(t - now))
        }
        None => t!("alarm.no-alarm"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_rounds_up_to_whole_seconds() {
        assert_eq!(hms(0), "00:00");
        assert_eq!(hms(1), "00:01");
        assert_eq!(hms(3_723_000), "1:02:03");
    }

    #[test]
    fn stopwatch_shows_hundredths_and_hours_when_needed() {
        assert_eq!(stopwatch_text(123_456), "02:03.45");
        assert_eq!(stopwatch_text(3_600_000), "1:00:00.00");
    }
}
