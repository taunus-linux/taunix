//! taunus-wallpaper [--seed N | --new] [--size WxH] [--out DIR]
//! Renders (or reuses) a wallpaper and prints its files, palette and the time it took.
fn main() {
    let mut args = std::env::args().skip(1);
    let (mut seed, mut size, mut out, mut new) = (None, (1280usize, 800usize), None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--seed" => seed = args.next().and_then(|v| v.parse().ok()),
            "--new" => new = true,
            "--size" => {
                size = args
                    .next()
                    .and_then(|v| {
                        let (w, h) = v.split_once('x')?;
                        Some((w.parse().ok()?, h.parse().ok()?))
                    })
                    .unwrap_or(size)
            }
            "--out" => out = args.next().map(std::path::PathBuf::from),
            _ => {
                eprintln!("usage: taunus-wallpaper [--seed N | --new] [--size WxH] [--out DIR]");
                std::process::exit(2);
            }
        }
    }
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
