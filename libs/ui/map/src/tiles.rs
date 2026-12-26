//! Tiles in memory: missing ones are fetched two at a time, the newest wish first, decoded off the
//! UI thread; kept while near the view.
use crate::decode::decode;
use crate::mercator::Key;
use crate::source::{load, trim_disk};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const WORKERS: usize = 2;
/// tiles kept in memory beyond those in view
const KEEP: usize = 150;
/// How long a tile that could not be fetched is left alone (the tile servers are shared).
const RETRY_AFTER: Duration = Duration::from_secs(30);

/// Tiles that failed, and when.
#[derive(Default)]
struct Failures(HashMap<Key, Instant>);

impl Failures {
    fn add(&mut self, key: Key, now: Instant) {
        self.0.retain(|_, at| now.duration_since(*at) < RETRY_AFTER);
        self.0.insert(key, now);
    }

    fn blocks(&self, key: Key, now: Instant) -> bool {
        self.0.get(&key).is_some_and(|at| now.duration_since(*at) < RETRY_AFTER)
    }
}

struct Inner {
    mem: HashMap<Key, Image>,
    pending: HashSet<Key>,
    failed: Failures,
    error: String,
    on_change: Rc<dyn Fn()>,
}

#[derive(Clone)]
pub struct Tiles {
    id: u64,
    inner: Rc<RefCell<Inner>>,
}

thread_local! {
    static LIVE: RefCell<HashMap<u64, Weak<RefCell<Inner>>>> = RefCell::new(HashMap::new());
}

struct Job {
    owner: u64,
    key: Key,
}

struct Queue {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
}

fn queue() -> &'static Queue {
    static Q: OnceLock<Queue> = OnceLock::new();
    Q.get_or_init(|| {
        for _ in 0..WORKERS {
            std::thread::spawn(work);
        }
        std::thread::spawn(trim_disk);
        Queue { jobs: Mutex::new(Vec::new()), ready: Condvar::new() }
    })
}

impl Tiles {
    pub fn new(on_change: impl Fn() + 'static) -> Tiles {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let inner = Rc::new(RefCell::new(Inner {
            mem: HashMap::new(),
            pending: HashSet::new(),
            failed: Failures::default(),
            error: String::new(),
            on_change: Rc::new(on_change),
        }));
        LIVE.with(|l| l.borrow_mut().insert(id, Rc::downgrade(&inner)));
        Tiles { id, inner }
    }

    /// The picture of `key`, or None (then it is fetched).
    pub fn get(&self, key: Key) -> Option<Image> {
        let mut i = self.inner.borrow_mut();
        if let Some(img) = i.mem.get(&key) {
            return Some(img.clone());
        }
        if !i.failed.blocks(key, Instant::now()) && i.pending.insert(key) {
            let q = queue();
            q.jobs.lock().unwrap().push(Job { owner: self.id, key });
            q.ready.notify_one();
        }
        None
    }

    /// Forgets tiles far from the view, and wishes no longer wanted.
    pub fn keep(&self, zoom: u8, wanted: &[crate::mercator::Visible]) {
        let near: HashSet<Key> = wanted.iter().map(|v| v.key).collect();
        let mut i = self.inner.borrow_mut();
        if i.mem.len() > near.len() + KEEP {
            i.mem.retain(|k, _| k.z == zoom || near.contains(k));
        }
        // wishes no longer in view are dropped (asked for again if they come back);
        // those being fetched stay
        let id = self.id;
        let mut dropped = Vec::new();
        queue().jobs.lock().unwrap().retain(|j| {
            let keep = j.owner != id || near.contains(&j.key);
            if !keep {
                dropped.push(j.key);
            }
            keep
        });
        for k in dropped {
            i.pending.remove(&k);
        }
    }

    pub fn busy(&self) -> bool {
        !self.inner.borrow().pending.is_empty()
    }

    pub fn error(&self) -> String {
        self.inner.borrow().error.clone()
    }
}

fn work() {
    let q = queue();
    loop {
        let job = {
            let mut jobs = q.jobs.lock().unwrap();
            loop {
                if let Some(j) = jobs.pop() {
                    break j;
                }
                jobs = q.ready.wait(jobs).unwrap();
            }
        };
        let r = load(job.key).and_then(|b| decode(&b));
        let (owner, key) = (job.owner, job.key);
        // fails only when the event loop is gone: nobody is left to tell
        let _ = slint::invoke_from_event_loop(move || arrived(owner, key, r));
    }
}

fn arrived(owner: u64, key: Key, r: Result<SharedPixelBuffer<Rgba8Pixel>, String>) {
    let Some(inner) = LIVE.with(|l| l.borrow().get(&owner).and_then(Weak::upgrade)) else {
        LIVE.with(|l| l.borrow_mut().remove(&owner));
        return;
    };
    let on_change = {
        let mut i = inner.borrow_mut();
        i.pending.remove(&key);
        match r {
            Ok(px) => {
                i.mem.insert(key, Image::from_rgba8(px));
                i.error.clear();
            }
            Err(e) => {
                i.failed.add(key, Instant::now());
                i.error = e;
            }
        }
        i.on_change.clone()
    };
    on_change();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_tile_waits_before_the_next_try() {
        let (key, now) = (Key { z: 1, x: 0, y: 0 }, Instant::now());
        let mut f = Failures::default();
        assert!(!f.blocks(key, now));
        f.add(key, now);
        assert!(f.blocks(key, now + RETRY_AFTER / 2));
        assert!(!f.blocks(key, now + RETRY_AFTER));
    }
}
