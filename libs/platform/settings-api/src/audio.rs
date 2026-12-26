//! The speaker (PipeWire, through wpctl).
use std::process::Command;
use taunus_companion_proto::api::{Audio, AudioSet};
use taunus_companion_proto::Error;

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

/// "Volume: 0.42" or "Volume: 0.42 [MUTED]".
fn parse(out: &str) -> Option<Audio> {
    let v: f32 = out.split_whitespace().nth(1)?.parse().ok()?;
    Some(Audio {
        volume: (v * 100.0).round().clamp(0.0, 100.0) as u8,
        mute: out.contains("[MUTED]"),
    })
}

/// Level and mute now. Fails if wpctl cannot be run or reports no speaker.
pub fn get() -> Result<Audio, Error> {
    let out = Command::new("wpctl")
        .args(["get-volume", SINK])
        .output()
        .map_err(|e| Error::failed(e.to_string()))?;
    parse(&String::from_utf8_lossy(&out.stdout)).ok_or_else(|| Error::failed("no speaker"))
}

fn wpctl(args: &[&str]) -> Result<(), Error> {
    match Command::new("wpctl").args(args).status() {
        Ok(s) if s.success() => Ok(()),
        _ => Err(Error::failed("wpctl failed")),
    }
}

/// The wpctl calls of a change, in order. A level above 0 unmutes unless `mute` says otherwise.
fn calls(set: AudioSet) -> Vec<[String; 2]> {
    let mut out = Vec::new();
    if let Some(v) = set.volume {
        out.push(["set-volume".to_string(), format!("{:.2}", f32::from(v.min(100)) / 100.0)]);
    }
    if let Some(m) = set.mute.or_else(|| set.volume.map(|v| v == 0)) {
        out.push(["set-mute".to_string(), u8::from(m).to_string()]);
    }
    out
}

/// Change level and/or mute; what the speaker is at afterwards. Fails if wpctl does.
pub fn set(set: AudioSet) -> Result<Audio, Error> {
    for [what, value] in calls(set) {
        wpctl(&[&what, SINK, &value])?;
    }
    get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpctl_in_and_out() {
        assert_eq!(parse("Volume: 0.42\n"), Some(Audio { volume: 42, mute: false }));
        assert_eq!(parse("Volume: 1.30 [MUTED]\n"), Some(Audio { volume: 100, mute: true }));
        assert_eq!(parse(""), None);
        let c = calls(AudioSet { volume: Some(200), mute: None });
        assert_eq!(c, [["set-volume", "1.00"], ["set-mute", "0"]].map(|a| a.map(str::to_string)));
        assert_eq!(
            calls(AudioSet { volume: None, mute: Some(true) }),
            [["set-mute", "1"].map(str::to_string)]
        );
        assert!(calls(AudioSet::default()).is_empty());
    }
}
