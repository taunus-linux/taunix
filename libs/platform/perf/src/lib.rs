//! Frames per second of a Slint window, measured from real frames (rendering notifier).
//!
//! `attach(window, app, on_text)` counts frames, calls `on_text` once a second with a short
//! summary (for an overlay) and appends one line per second to the session log
//! `$XDG_RUNTIME_DIR/taunus/fps-<app>.log` (tmpfs: gone after reboot). Idle windows draw nothing,
//! so they report 0 fps; seconds without frames are not logged.
//! `TAUNUS_FPS_TRACE=1` also prints every frame gap to stderr.
use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Frame timings collected since the last report.
#[derive(Default)]
struct Stats {
    frames: u32,
    last: Option<Instant>,
    worst: Duration,
    render: Duration,
    before: Option<Instant>,
}

impl Stats {
    fn frame_done(&mut self, now: Instant) {
        self.frames += 1;
        if let Some(before) = self.before.take() {
            self.render += now - before;
        }
        if let Some(last) = self.last {
            self.worst = self.worst.max(now - last);
        }
        self.last = Some(now);
    }

    fn worst_ms(&self) -> f64 {
        self.worst.as_secs_f64() * 1000.0
    }

    fn render_ms_per_frame(&self) -> f64 {
        if self.frames == 0 {
            return 0.0;
        }
        self.render.as_secs_f64() * 1000.0 / self.frames as f64
    }
}

pub fn log_path(app: &str) -> PathBuf {
    taunus_core::paths::runtime_dir().join("taunus").join(format!("fps-{app}.log"))
}

/// Start measuring. Keep the returned timer alive as long as the overlay should update.
pub fn attach(
    window: &slint::Window,
    app: &str,
    on_text: impl Fn(slint::SharedString) + 'static,
) -> slint::Timer {
    let stats = Rc::new(RefCell::new(Stats::default()));
    count_frames(window, stats.clone());

    let path = log_path(app);
    let mut log = open_log(&path);
    let pid = std::process::id();
    append_line(
        &mut log,
        &path,
        format_args!(
            "# {app} pid {pid} started; columns: unix-time fps worst-gap-ms render-ms/frame"
        ),
    );
    let started = Instant::now();
    let timer = slint::Timer::default();
    let mut tick = Instant::now();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        let now = Instant::now();
        let secs = (now - tick).as_secs_f64().max(0.001);
        tick = now;
        // start over: the gap to the previous second's last frame must not count as a slow frame
        let stats = std::mem::take(&mut *stats.borrow_mut());
        if stats.frames == 0 {
            on_text(format!("idle · {:.0} s", (now - started).as_secs_f64()).into());
            return;
        }
        let fps = stats.frames as f64 / secs;
        let worst = stats.worst_ms();
        let render = stats.render_ms_per_frame();
        on_text(format!("{fps:.0} fps · worst {worst:.0} ms · draw {render:.1} ms").into());
        let time = unix_time();
        append_line(&mut log, &path, format_args!("{time:.1} {fps:.1} {worst:.1} {render:.2}"));
    });
    timer
}

/// Feed every rendered frame of `window` into `stats`.
fn count_frames(window: &slint::Window, stats: Rc<RefCell<Stats>>) {
    let trace = std::env::var_os("TAUNUS_FPS_TRACE").is_some();
    let mut prev: Option<Instant> = None;
    // the window's one rendering notifier is shared with the other developer tools
    taunus_devtools::on_render(window, move |state, _| {
        let mut stats = stats.borrow_mut();
        let now = Instant::now();
        match state {
            slint::RenderingState::BeforeRendering => stats.before = Some(now),
            slint::RenderingState::AfterRendering => {
                stats.frame_done(now);
                if trace {
                    let gap = prev.map_or(0.0, |p| (now - p).as_secs_f64() * 1000.0);
                    eprintln!("frame gap {gap:6.1} ms");
                }
                prev = Some(now);
            }
            _ => {}
        }
    });
}

fn open_log(path: &Path) -> Option<std::fs::File> {
    path.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(path))
        .map_err(|e| report(path, &e))
        .ok()
}

/// Write one line. A failed write is reported once and ends the logging.
fn append_line(log: &mut Option<impl Write>, path: &Path, line: std::fmt::Arguments) {
    let Some(writer) = log else { return };
    if let Err(e) = writeln!(writer, "{line}") {
        report(path, &e);
        *log = None;
    }
}

fn report(path: &Path, error: &std::io::Error) {
    eprintln!("taunus-perf: {}: {error}", path.display());
}

fn unix_time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FullDisk;

    impl Write for FullDisk {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::StorageFull.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_failed_write_ends_the_log() {
        let mut log = Some(FullDisk);
        append_line(&mut log, Path::new("fps-test.log"), format_args!("line"));
        assert!(log.is_none());
    }

    #[test]
    fn a_good_write_keeps_the_log() {
        let mut log = Some(Vec::new());
        append_line(&mut log, Path::new("fps-test.log"), format_args!("{} fps", 60));
        assert_eq!(log.as_deref(), Some(b"60 fps\n".as_slice()));
    }

    #[test]
    fn stats_keep_the_worst_gap_and_average_draw_time() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut stats = Stats::default();
        for (before, after) in [(0, 2), (16, 20), (60, 66)] {
            stats.before = Some(at(before));
            stats.frame_done(at(after));
        }
        assert_eq!(stats.frames, 3);
        assert_eq!(stats.worst_ms().round(), 46.0);
        assert_eq!(stats.render_ms_per_frame().round(), 4.0);
    }
}
