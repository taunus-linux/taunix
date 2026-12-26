//! Always-on display settings (Settings > Display).
use super::Settings;

pub const AOD_CLOCK_NAMES: [&str; 3] = ["Small", "Medium", "Large"];
/// backlight fraction while the always-on display shows
pub const AOD_LIGHT: [f32; 3] = [0.03, 0.08, 0.18];

/// Always-on display settings (see Settings::aod).
#[derive(Clone, Debug, PartialEq)]
pub struct Aod {
    pub on: bool,
    /// clock size: index into AOD_CLOCK_NAMES
    pub clock: usize,
    pub date: bool,
    /// dimmed wallpaper behind the clock instead of black
    pub wallpaper: bool,
    /// brightness: index into AOD_LIGHT
    pub light: usize,
    /// only between `from` and `until` (minutes of the day; may pass midnight)
    pub scheduled: bool,
    pub from: u32,
    pub until: u32,
}

impl Aod {
    /// Whether the always-on display shows at `minute` of the day (0..1440).
    pub fn shows_at(&self, minute: u32) -> bool {
        if !self.on {
            return false;
        }
        if !self.scheduled || self.from == self.until {
            return true;
        }
        if self.from < self.until {
            (self.from..self.until).contains(&minute)
        } else {
            minute >= self.from || minute < self.until
        }
    }
}

/// "07:30" for a minute of the day.
pub fn hhmm(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60 % 24, minute % 60)
}

impl Settings {
    /// Always-on display: shown instead of a black screen when the screen turns off.
    pub fn aod(&self) -> Aod {
        let step = |k: &str, d: i64| self.int(k).unwrap_or(d).clamp(0, 2) as usize;
        Aod {
            on: self.bool("aod"),
            clock: step("aod_clock", 1),
            date: self.get("aod_date").and_then(|v| v.as_bool()).unwrap_or(true),
            wallpaper: self.bool("aod_wallpaper"),
            light: step("aod_light", 1),
            scheduled: self.bool("aod_sched"),
            from: self.int("aod_from").unwrap_or(7 * 60).rem_euclid(24 * 60) as u32,
            until: self.int("aod_until").unwrap_or(23 * 60).rem_euclid(24 * 60) as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn aod(from: u32, until: u32) -> Aod {
        Aod {
            on: true,
            clock: 1,
            date: true,
            wallpaper: false,
            light: 1,
            scheduled: true,
            from,
            until,
        }
    }
    #[test]
    fn schedule_window() {
        let day = aod(7 * 60, 23 * 60);
        assert!(
            day.shows_at(7 * 60)
                && day.shows_at(12 * 60)
                && !day.shows_at(23 * 60)
                && !day.shows_at(3 * 60)
        );
        let night = aod(22 * 60, 6 * 60);
        assert!(
            night.shows_at(23 * 60)
                && night.shows_at(0)
                && night.shows_at(5 * 60 + 59)
                && !night.shows_at(12 * 60)
        );
        assert!(Aod { scheduled: false, ..aod(1, 2) }.shows_at(600));
        assert!(!Aod { on: false, ..aod(0, 1440) }.shows_at(600));
        assert_eq!(hhmm(7 * 60 + 5), "07:05");
    }
}
