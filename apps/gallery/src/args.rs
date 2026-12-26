//! The command line. A value that cannot be used is an error, not a silent default.
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub struct Args {
    /// the wallpaper's seed; None: a random one
    pub seed: Option<u64>,
    /// write one PNG per page here instead of opening a window
    pub shot: Option<PathBuf>,
    /// index into the text sizes (larger ones mean the largest)
    pub text_step: usize,
    /// draw on the framebuffer
    pub fb: bool,
    /// --form-factor tv
    pub tv: bool,
}

impl Args {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut out = Args { seed: None, shot: None, text_step: 1, fb: false, tv: false };
        while let Some(flag) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
            match flag.as_str() {
                "--seed" => out.seed = Some(number(&flag, &value()?)?),
                "--shot" => out.shot = Some(value()?.into()),
                "--text-step" => out.text_step = number(&flag, &value()?)?,
                "--fb" => out.fb = true,
                "--form-factor" => {
                    out.tv = match value()?.as_str() {
                        "tv" => true,
                        "tab" => false,
                        other => return Err(format!("{flag}: tv or tab, not {other:?}")),
                    }
                }
                _ => return Err(format!("unknown argument {flag:?}")),
            }
        }
        Ok(out)
    }
}

fn number<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("{flag}: not a number: {value:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn reads_every_flag() {
        let all = parse(&[
            "--seed",
            "7",
            "--shot",
            "out",
            "--text-step",
            "3",
            "--fb",
            "--form-factor",
            "tv",
        ]);
        let shot = Some("out".into());
        let want = Args { seed: Some(7), shot, text_step: 3, fb: true, tv: true };
        assert_eq!(all, Ok(want));
        let none = Args { seed: None, shot: None, text_step: 1, fb: false, tv: false };
        assert_eq!(parse(&[]), Ok(none));
    }

    #[test]
    fn bad_input_is_an_error() {
        for bad in [
            &["--seed", "x"][..],
            &["--seed"],
            &["--shot"],
            &["--text-step", "-1"],
            &["--form-factor", "phone"],
            &["--sead", "1"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
