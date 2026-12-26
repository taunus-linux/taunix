//! Frames per second of a Slint window, measured from real frames (rendering notifier).
//!
//! `attach(window, app, on_text)` counts frames, calls `on_text` once a second with a short
//! summary (for an overlay) and appends one line per second to the session log
//! `$XDG_RUNTIME_DIR/taunus/fps-<app>.log` (tmpfs: gone after reboot). Idle windows draw nothing,
//! so they report 0 fps; seconds without frames are not logged.
//! `TAUNUS_FPS_TRACE=1` also prints every frame gap to stderr.
use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Stats {
    frames: u32,
    last: Option<Instant>,
    worst: Duration,
    render: Duration,
    before: Option<Instant>,
}

pub fn log_path(app: &str) -> std::path::PathBuf {
    taunus_core::paths::runtime_dir().join("taunus").join(format!("fps-{app}.log"))
}

/// Start measuring. Keep the returned timer alive as long as the overlay should update.
pub fn attach(
    window: &slint::Window,
    app: &str,
    on_text: impl Fn(slint::SharedString) + 'static,
) -> slint::Timer {
    let stats = Rc::new(RefCell::new(Stats::default()));
    let s = stats.clone();
    let trace = std::env::var_os("TAUNUS_FPS_TRACE").is_some();
    let mut prev: Option<Instant> = None;
    // the window's one rendering notifier is shared with the other developer tools
    taunus_devtools::on_render(window, move |state, _| {
        let mut s = s.borrow_mut();
        let now = Instant::now();
        match state {
            slint::RenderingState::BeforeRendering => s.before = Some(now),
            slint::RenderingState::AfterRendering => {
                s.frames += 1;
                if let Some(b) = s.before.take() {
                    s.render += now - b;
                }
                if let Some(l) = s.last {
                    s.worst = s.worst.max(now - l);
                }
                if trace {
                    let gap = prev.map_or(0.0, |p| (now - p).as_secs_f64() * 1000.0);
                    eprintln!("frame gap {gap:6.1} ms");
                }
                prev = Some(now);
                s.last = Some(now);
            }
            _ => {}
        }
    });

    let path = log_path(app);
    let mut log = std::fs::create_dir_all(path.parent().unwrap())
        .and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(&path))
        .map_err(|e| eprintln!("taunus-perf: {}: {e}", path.display()))
        .ok();
    if let Some(f) = log.as_mut() {
        let _ = writeln!(
            f,
            "# {app} pid {} started; columns: unix-time fps worst-gap-ms render-ms/frame",
            std::process::id()
        );
    }
    let started = Instant::now();
    let timer = slint::Timer::default();
    let mut tick = Instant::now();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        let now = Instant::now();
        let secs = (now - tick).as_secs_f64().max(0.001);
        tick = now;
        let mut s = stats.borrow_mut();
        let fps = s.frames as f64 / secs;
        let worst = s.worst.as_secs_f64() * 1000.0;
        let render =
            if s.frames > 0 { s.render.as_secs_f64() * 1000.0 / s.frames as f64 } else { 0.0 };
        if s.frames > 0 {
            on_text(format!("{fps:.0} fps · worst {worst:.0} ms · draw {render:.1} ms").into());
            if let Some(f) = log.as_mut() {
                let t = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.0, |d| d.as_secs_f64());
                let _ = writeln!(f, "{t:.1} {fps:.1} {worst:.1} {render:.2}");
            }
        } else {
            on_text(format!("idle · {:.0} s", (now - started).as_secs_f64()).into());
        }
        // the gap since the last frame of the previous second must not count as a slow frame
        *s = Stats { last: None, ..Default::default() };
    });
    timer
}
