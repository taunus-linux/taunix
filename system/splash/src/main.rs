//! taunus-splash: the boot screen. Shows the wordmark and a loading bar until the shell is up. Runs
//! as root, writes /dev/fb0 directly (fbcon is unbound so the kernel's and OpenRC's text does not
//! draw over it).
//!
//! The bar follows the boot: the share of OpenRC services (sysinit, boot, default) that have
//! started fills the first 80 %, then it creeps on while labwc and the shell start, and completes
//! when the shell says it is ready (`/tmp/taunus-ready`, written by taunus-shell once the home
//! screen is up).
//!
//! Started by /init before anything else (so first-boot setup and the wait before OpenRC are
//! covered too); the OpenRC service only makes sure one is running. While a task writes a
//! percentage into `/run/taunus-progress` (first-boot setup) the bar shows that instead, and starts
//! over when the file goes. `taunus-splash --update BYTES` follows the writer of a system image
//! (taunus-flash runs it from RAM while the system partition is being overwritten). The picture is
//! turned by the device profile's display.rotation, like the session's.
//!
//! The fill of the bar is kept in /run/taunus-splash.fill: taunus-shell's first surface is a copy
//! of this screen (labwc shows black until a client draws) that goes on from there and fades into
//! the lock screen.
//!
//! `taunus-splash --shot FILE.ppm [PERCENT [update|setup]]` draws one frame (1280x800) into a file:
//! the preview on a PC.
mod fb;
mod progress;
mod run;
mod screen;

use screen::{pixel, Label};

/// --shot's picture
const SHOT_W: usize = 1280;
const SHOT_H: usize = 800;

/// --shot's PERCENT argument; left out means 60.
fn shot_percent(arg: Option<&str>) -> Result<f32, String> {
    let Some(text) = arg else { return Ok(60.0) };
    text.parse().map_err(|e| format!("bad percentage {text:?}: {e}"))
}

/// --update's BYTES argument.
fn image_size(arg: Option<&str>) -> Result<u64, String> {
    let text = arg.ok_or("--update needs the image size in bytes")?;
    text.parse().map_err(|e| format!("bad image size {text:?}: {e}"))
}

/// Write one frame as a PPM picture.
fn shot(path: &str, percent: f32, label: Label) {
    let mut out = format!("P6\n{SHOT_W} {SHOT_H}\n255\n").into_bytes();
    for y in 0..SHOT_H {
        for x in 0..SHOT_W {
            out.extend_from_slice(&pixel(x, y, (SHOT_W, SHOT_H), percent / 100.0, label));
        }
    }
    std::fs::write(path, out).unwrap_or_else(|e| panic!("taunus-splash: writing {path}: {e}"));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    if arg(0) == Some("--shot") {
        let percent = shot_percent(arg(2)).unwrap_or_else(|e| {
            eprintln!("taunus-splash: {e}");
            60.0
        });
        let label = match arg(3) {
            Some("update") => Label::Update,
            Some("setup") => Label::Setup,
            _ => Label::None,
        };
        shot(arg(1).unwrap_or("/tmp/splash.ppm"), percent, label);
        return;
    }
    // `--update BYTES`: a system image of that size is being written (taunus-flash). A bad size
    // still shows the update screen: the write goes on either way.
    let update = (arg(0) == Some("--update")).then(|| {
        image_size(arg(1)).unwrap_or_else(|e| {
            eprintln!("taunus-splash: {e}");
            1
        })
    });
    run::run(update);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_arguments_are_errors() {
        assert_eq!(image_size(Some("1024")), Ok(1024));
        assert!(image_size(None).is_err());
        assert!(image_size(Some("1G")).is_err());
        assert_eq!(shot_percent(None), Ok(60.0));
        assert_eq!(shot_percent(Some("37")), Ok(37.0));
        assert!(shot_percent(Some("half")).is_err());
    }
}
