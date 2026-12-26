//! taunus-wallpaper [--seed N | --new] [--size WxH] [--out DIR]
//! Renders (or reuses) a wallpaper and prints its files, palette and the time it took.
use std::path::PathBuf;

const USAGE: &str = "usage: taunus-wallpaper [--seed N | --new] [--size WxH] [--out DIR]";

struct Args {
    seed: Option<u64>,
    size: (usize, usize),
    out: Option<PathBuf>,
    new: bool,
}

/// `WxH`, at least 2×2 (the blurred twin is half that).
fn parse_size(v: &str) -> Option<(usize, usize)> {
    let (w, h) = v.split_once('x')?;
    let side = |s: &str| s.parse().ok().filter(|n| *n >= 2);
    Some((side(w)?, side(h)?))
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args { seed: None, size: (1280, 800), out: None, new: false };
    while let Some(flag) = args.next() {
        if flag == "--new" {
            parsed.new = true;
            continue;
        }
        if !matches!(flag.as_str(), "--seed" | "--size" | "--out") {
            return Err(format!("unknown argument {flag}"));
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let bad = || format!("bad value for {flag}: {value}");
        match flag.as_str() {
            "--seed" => parsed.seed = Some(value.parse().map_err(|_| bad())?),
            "--size" => parsed.size = parse_size(&value).ok_or_else(bad)?,
            _ => parsed.out = Some(PathBuf::from(value)),
        }
    }
    Ok(parsed)
}

fn main() {
    let Args { seed, size, out, new } = parse(std::env::args().skip(1)).unwrap_or_else(|e| {
        eprintln!("taunus-wallpaper: {e}\n{USAGE}");
        std::process::exit(2);
    });
    let seed = seed.unwrap_or_else(|| {
        if new {
            taunus_wallpaper::new_seed()
        } else {
            taunus_wallpaper::current_seed()
        }
    });
    let custom = out.is_some();
    let dir = out.unwrap_or_else(taunus_wallpaper::cache_dir);
    let t = std::time::Instant::now();
    match taunus_wallpaper::ensure_in(&dir, seed, size.0, size.1) {
        Ok(wp) => {
            println!("seed {seed}  {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
            println!("{}\n{}", wp.sharp.display(), wp.blur.display());
            println!(
                "accent {}  surface {}",
                taunus_wallpaper::hex(wp.scheme.accent),
                taunus_wallpaper::hex(wp.scheme.surface)
            );
            if new && !custom {
                taunus_wallpaper::prune(seed);
            }
        }
        Err(e) => {
            eprintln!("taunus-wallpaper: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(line: &str) -> Result<Args, String> {
        parse(line.split_whitespace().map(str::to_string))
    }

    #[test]
    fn rejects_bad_arguments() {
        let ok = run("--seed 7 --size 640x400 --out /x --new").unwrap();
        assert_eq!((ok.seed, ok.size, ok.new), (Some(7), (640, 400), true));
        assert_eq!(ok.out, Some(PathBuf::from("/x")));
        assert_eq!(run("").unwrap().size, (1280, 800));
        for bad in ["--seed x", "--seed", "--size 640", "--size 0x0", "--size 1x800", "--out", "-q"]
        {
            assert!(run(bad).is_err(), "{bad}");
        }
    }
}
