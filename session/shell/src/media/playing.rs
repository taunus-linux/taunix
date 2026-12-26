//! What a phone plays, as taunus-castd tells it.
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub device: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub playing: bool,
    pub controls: bool,
    /// the cover, a file castd fetched ("" none)
    pub art: String,
}

impl Playing {
    pub fn parse(v: &serde_json::Value) -> Option<Playing> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        v.is_object().then(|| Playing {
            device: s("device"),
            title: s("title"),
            artist: s("artist"),
            album: s("album"),
            duration_ms: v["duration"].as_u64().unwrap_or(0),
            position_ms: v["position"].as_u64().unwrap_or(0),
            playing: v["status"] == "playing",
            controls: v["controls"].as_bool().unwrap_or(false),
            art: s("art"),
        })
    }

    /// Where the song is `since` the position was told (it runs on while playing).
    pub fn position_at(&self, since: Duration) -> u64 {
        let p = self.position_ms + if self.playing { since.as_millis() as u64 } else { 0 };
        if self.duration_ms > 0 {
            p.min(self.duration_ms)
        } else {
            p
        }
    }
}

/// 3:07, 1:02:03
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Open the view: playback started (nothing played before, or it was paused).
pub fn starts(before: Option<&Playing>, now: &Playing) -> bool {
    now.playing && !before.is_some_and(|b| b.playing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_castd() {
        let v = serde_json::json!({
            "device": "Ada's phone", "title": "Song", "artist": "Band", "album": "",
            "duration": 200000, "position": 42000, "status": "playing", "controls": true,
            "art": "/run/c.jpg"
        });
        let p = Playing::parse(&v).unwrap();
        assert!(
            p.playing
                && p.controls
                && p.title == "Song"
                && p.duration_ms == 200_000
                && p.art == "/run/c.jpg"
        );
        assert!(Playing::parse(&serde_json::Value::Null).is_none());
    }

    #[test]
    fn position_runs_while_playing() {
        let mut p =
            Playing { position_ms: 1000, duration_ms: 5000, playing: true, ..Default::default() };
        assert_eq!(p.position_at(Duration::from_millis(1500)), 2500);
        assert_eq!(p.position_at(Duration::from_secs(60)), 5000, "not past the end");
        p.playing = false;
        assert_eq!(p.position_at(Duration::from_secs(3)), 1000);
    }

    #[test]
    fn clocks() {
        assert_eq!(clock(187_400), "3:07");
        assert_eq!(clock(3_723_000), "1:02:03");
        assert_eq!(clock(0), "0:00");
    }

    #[test]
    fn opens_when_playback_starts() {
        let playing = Playing { playing: true, ..Default::default() };
        let paused = Playing::default();
        assert!(starts(None, &playing));
        assert!(starts(Some(&paused), &playing));
        assert!(
            !starts(Some(&playing), &Playing { title: "next".into(), ..playing.clone() }),
            "next song: no"
        );
        assert!(!starts(None, &paused));
    }
}
