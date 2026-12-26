//! AirPlay (classic): how shairport-sync is run.
use std::process::Command;

pub const PROGRAM: &str = "shairport-sync";

/// Everything is given here (the package's /etc/shairport-sync.conf is not read): announced through Avahi under
/// `name`, playing into PipeWire through its ALSA device.
pub fn command(name: &str) -> Command {
    let mut c = Command::new(PROGRAM);
    c.args(["-c", "/dev/null", "-a", name, "-o", "alsa", "--", "-d", "pipewire"]);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_and_played_into_pipewire() {
        let c = command("Kitchen speaker");
        let args: Vec<_> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(
            args,
            ["-c", "/dev/null", "-a", "Kitchen speaker", "-o", "alsa", "--", "-d", "pipewire"]
        );
    }
}
