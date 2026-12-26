//! The speaker's first volume, from what `amixer` says.

/// From `amixer sget`'s output: every channel's percentage.
pub fn amixer_percents(out: &str) -> Vec<u8> {
    out.lines()
        .filter(|l| {
            l.trim_start().starts_with(|c: char| c.is_ascii_alphabetic()) && l.contains(':')
        })
        .filter_map(|l| {
            let a = l.find('[')?;
            l[a + 1..].split(']').next()?.strip_suffix('%')?.parse().ok()
        })
        .collect()
}

/// The driver left the volume where it starts (all channels at 0): set the profile's.
pub fn needs_initial_volume(percents: &[u8]) -> bool {
    !percents.is_empty() && percents.iter().all(|p| *p == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amixer_output() {
        let out = concat!(
            "Simple mixer control 'Master',0\n",
            "  Capabilities: pvolume\n",
            "  Playback channels: Front Left - Front Right\n",
            "  Limits: Playback 0 - 158\n",
            "  Mono:\n",
            "  Front Left: Playback 119 [75%]\n",
            "  Front Right: Playback 119 [75%]\n",
        );
        assert_eq!(amixer_percents(out), [75, 75]);
        assert!(!needs_initial_volume(&amixer_percents(out)));
        let zero = out.replace("119 [75%]", "0 [0%]");
        assert!(needs_initial_volume(&amixer_percents(&zero)));
        let mono = "Simple mixer control 'Master',0\n  Mono: Playback 0 [0%] [-99.99dB]\n";
        assert_eq!(amixer_percents(mono), [0]);
        assert!(!needs_initial_volume(&[]));
        assert!(!needs_initial_volume(&[0, 3]));
    }
}
