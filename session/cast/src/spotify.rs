//! Spotify Connect: how spotifyd is run.
use std::path::Path;
use std::process::Command;

pub const PROGRAM: &str = "spotifyd";

/// Everything is given here: the package's /etc/spotifyd.conf (ALSA, a mixer) and a config of the
/// user's are not read. Phones on the network find the speaker and hand it their own sign-in, kept
/// in `cache` only.
pub fn command(name: &str, cache: &Path) -> Command {
    let mut c = Command::new(PROGRAM);
    c.args(["--no-daemon", "--config-path", "/dev/null"])
        .args([
            "--backend",
            "pulseaudio",
            "--device-type",
            "speaker",
            "--bitrate",
            "320",
            "--no-audio-cache=true",
        ])
        .args(["--device-name", name])
        .arg("--cache-path")
        .arg(cache);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_and_kept_in_the_cache_given() {
        let c = command("Kitchen speaker", Path::new("/run/user/1000/x"));
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        let after = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str());
        assert_eq!(after("--device-name"), Some("Kitchen speaker"));
        assert_eq!(after("--cache-path"), Some("/run/user/1000/x"));
        assert_eq!(after("--config-path"), Some("/dev/null"));
        assert!(args.iter().any(|a| a == "--no-daemon"), "it has to stay our child");
    }
}
