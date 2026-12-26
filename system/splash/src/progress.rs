//! Where the bar is heading: the boot's services, a task's own percentage or a system update.
use std::time::{Duration, Instant};

const PROGRESS: &str = "/run/taunus-progress";

fn names(dir: &str) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default()
}

/// Share of the services of the boot runlevels that are up.
fn services_up() -> f32 {
    let mut all: Vec<String> = ["sysinit", "boot", "default"]
        .iter()
        .flat_map(|l| names(&format!("/etc/runlevels/{l}")))
        .collect();
    all.sort();
    all.dedup();
    if all.is_empty() {
        return 0.0;
    }
    let started = names("/run/openrc/started");
    all.iter().filter(|s| started.contains(s)).count() as f32 / all.len() as f32
}

/// Where the bar is heading: the services up to 80 %, then 20 % more over the next 20 s while the
/// session starts, never quite complete until the shell says so.
fn target(up: f32, since_services_done: Option<Duration>) -> f32 {
    let base = 0.8 * up.clamp(0.0, 1.0);
    match since_services_done {
        Some(t) => base + 0.18 * (1.0 - (-t.as_secs_f32() / 8.0).exp()),
        None => base,
    }
}

/// Bytes written so far and read back so far by the update's second phase: taunus-flash writes
/// "WRITTEN READ" into /run/taunus-flash.io.
fn update_io() -> Option<(u64, u64)> {
    let t = std::fs::read_to_string("/run/taunus-flash.io").ok()?;
    let mut w = t.split_whitespace().map(|v| v.parse::<u64>().ok());
    Some((w.next()??, w.next()??))
}

/// Where the bar is during an update of `size` bytes: writing is the first half, checking what was
/// written the second.
fn update_progress(size: u64, shown: f32) -> f32 {
    let f = |n: u64| (n as f32 / size.max(1) as f32).clamp(0.0, 1.0);
    match update_io() {
        Some((_, r)) if r > 0 => 0.5 + 0.5 * f(r),
        Some((w, _)) => 0.5 * f(w),
        None => shown,
    }
}

/// A task that reports its progress itself (first-boot setup): `echo 40 > /run/taunus-progress`,
/// removed when done.
fn progress_file() -> Option<f32> {
    let v: f32 = std::fs::read_to_string(PROGRESS).ok()?.trim().parse().ok()?;
    Some((v / 100.0).clamp(0.0, 1.0))
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Source {
    Services,
    Task,
    Update,
}

pub struct Progress {
    /// Some(bytes of the image) while a system update is being written
    update: Option<u64>,
    services_done_at: Option<Instant>,
}

impl Progress {
    pub fn new(update: Option<u64>) -> Progress {
        Progress { update, services_done_at: None }
    }

    /// Who fills the bar now, and how full it should get. `ready`: the shell is up; `shown`: the
    /// bar as it is.
    pub fn goal(&mut self, ready: bool, shown: f32) -> (Source, f32) {
        if let Some(size) = self.update {
            return (Source::Update, update_progress(size, shown));
        }
        if let Some(p) = progress_file() {
            return (Source::Task, p);
        }
        let up = services_up();
        if up >= 0.999 && self.services_done_at.is_none() {
            self.services_done_at = Some(Instant::now());
        }
        let since = self.services_done_at.map(|t| t.elapsed());
        (Source::Services, if ready { 1.0 } else { target(up, since) })
    }
}
