//! Copy, move and delete on a thread of their own.
use crate::{Files, FilesWindow};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use taunus_app::ComponentHandle;
use taunus_fs::{OnClash, Result, Root};

pub enum Work {
    Transfer { sources: Vec<PathBuf>, dest: PathBuf, moves: bool, on_clash: OnClash },
    Delete(Vec<PathBuf>),
}

pub struct Job {
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<()>>>>,
}

impl Job {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// None while it runs.
    pub fn result(&self) -> Option<Result<()>> {
        self.result.lock().ok()?.take()
    }
}

/// `Files.job-done` is called on the UI thread when it has ended.
pub fn start(ui: &FilesWindow, root: Root, work: Work) -> Job {
    let job = Job { cancel: Arc::default(), result: Arc::default() };
    let (cancel, result, weak) = (job.cancel.clone(), job.result.clone(), ui.as_weak());
    std::thread::spawn(move || {
        // the shell must not end us halfway
        let _busy = taunus_core::lifecycle::busy();
        let mut told = Instant::now();
        let done = match work {
            Work::Delete(items) => taunus_fs::delete(&root, &items),
            Work::Transfer { sources, dest, moves, on_clash } => {
                taunus_fs::transfer(&root, &sources, &dest, moves, on_clash, &cancel, &mut |p| {
                    if told.elapsed() < Duration::from_millis(100) {
                        return;
                    }
                    told = Instant::now();
                    let (fraction, name) =
                        (p.done as f32 / p.total.max(1) as f32, p.name.to_string());
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        ui.global::<Files>().set_progress(fraction);
                        ui.global::<Files>().set_ask_text(name.into());
                    });
                })
            }
        };
        if let Ok(mut r) = result.lock() {
            *r = Some(done);
        }
        let _ = weak.upgrade_in_event_loop(|ui| ui.global::<Files>().invoke_job_done());
    });
    job
}
