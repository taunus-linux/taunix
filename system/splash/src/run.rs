//! The screen's life: wait for the framebuffer, then move the bar until the shell is up.
use crate::fb::{quiet_console, Fb};
use crate::progress::{Progress, Source};
use crate::screen::{bar_pos, Label, BAR_H, BAR_W};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const READY: &str = "/tmp/taunus-ready";
/// The bar as last drawn: the shell's copy of this screen goes on from there once labwc has the
/// screen.
const FILL: &str = "/run/taunus-splash.fill";

/// Started from /init, the display driver may still be coming up: retries for 10 s.
fn open_framebuffer() -> Option<Fb> {
    let mut last_error = String::new();
    for _ in 0..100 {
        match Fb::open() {
            Ok(fb) => return Some(fb),
            Err(e) => last_error = e,
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("taunus-splash: no framebuffer: {last_error}");
    None
}

/// Remove a file that may not be there.
fn remove_stale(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The bar one frame later: it only moves forward, smoothly.
fn step(shown: f32, goal: f32, ready: bool) -> f32 {
    let next = shown.max(shown + (goal - shown) * 0.12);
    if ready && next > 0.995 {
        1.0
    } else {
        next
    }
}

/// `update`: Some(bytes of the image) while a system update is being written (the bar follows the
/// writer).
pub fn run(update: Option<u64>) {
    let Some(mut fb) = open_framebuffer() else {
        return;
    };
    quiet_console();
    // a ready mark from an earlier boot (or session) is not this boot's
    if update.is_none() {
        if let Err(e) = remove_stale(Path::new(READY)) {
            eprintln!("taunus-splash: removing {READY}: {e}");
        }
    }
    let (mut source, mut label, limit, frame) = if update.is_some() {
        (Source::Update, Label::Update, Duration::from_secs(3600), Duration::from_millis(250))
    } else {
        (Source::Services, Label::None, Duration::from_secs(900), Duration::from_millis(60))
    };
    let (lw, lh) = fb.size();
    fb.draw(0, 0, lw, lh, 0.0, label);
    let started = Instant::now();
    let (bx, by) = bar_pos(lw, lh);
    let mut progress = Progress::new(update);
    let mut shown = 0.0f32;
    let mut last_drawn = -1.0f32;
    let mut fill_failed = false;
    while started.elapsed() < limit {
        let ready = update.is_none() && Path::new(READY).exists();
        let (src, goal) = progress.goal(ready, shown);
        // another job took over the bar (first-boot setup finished, the services start): it
        // starts over
        if src != source {
            source = src;
            shown = 0.0;
            last_drawn = -1.0;
            label = if src == Source::Task { Label::Setup } else { Label::None };
            fb.draw(0, 0, lw, lh, 0.0, label);
        }
        shown = step(shown, goal, ready);
        if (shown - last_drawn).abs() > 0.0005 || last_drawn < 0.0 {
            fb.draw(bx.saturating_sub(2), by.saturating_sub(2), BAR_W + 4, BAR_H + 4, shown, label);
            last_drawn = shown;
            if source == Source::Services {
                if let Err(e) = std::fs::write(FILL, format!("{shown:.4}")) {
                    // said once: this runs every frame
                    if !fill_failed {
                        eprintln!("taunus-splash: writing {FILL}: {e}");
                    }
                    fill_failed = true;
                }
            }
        }
        // only the boot ends the screen (a task or an update at 100 % is followed by what comes
        // next)
        if shown >= 1.0 && source == Source::Services {
            std::thread::sleep(Duration::from_millis(350));
            return;
        }
        std::thread::sleep(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_file_is_ignored_when_removing() {
        let dir = std::env::temp_dir().join(format!("splash-stale-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(remove_stale(&dir.join("absent")).is_ok());
        // remove_file refuses a directory
        assert!(remove_stale(&dir).is_err());
        std::fs::remove_dir(&dir).unwrap();
    }
}
