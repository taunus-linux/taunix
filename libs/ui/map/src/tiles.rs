//! Tiles: from the disk cache (~/.cache/taunus/tiles, fresh for 30 days) or tile.openstreetmap.org, two at a time,
//! the newest wish first, decoded off the UI thread; kept in memory while near the view.
use crate::mercator::Key;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

const FRESH: Duration = Duration::from_secs(30 * 24 * 3600);
const WORKERS: usize = 2;
/// tiles kept in memory beyond those in view
const KEEP: usize = 150;

struct Inner {
    mem: HashMap<Key, Image>,
    pending: HashSet<Key>,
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
        if i.pending.insert(key) {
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
        // wishes no longer in view are dropped (asked for again if they come back); those being fetched stay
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
        let r = load(job.key);
        let (owner, key) = (job.owner, job.key);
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
            Err(e) => i.error = e,
        }
        i.on_change.clone()
    };
    on_change();
}

fn path(z: u8, x: u32, y: u32) -> PathBuf {
    taunus_core::paths::cache_dir()
        .join("tiles")
        .join(z.to_string())
        .join(x.to_string())
        .join(format!("{y}.png"))
}

fn load(k: Key) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let p = path(k.z, k.x, k.y);
    let cached = std::fs::read(&p).ok();
    let fresh = std::fs::metadata(&p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < FRESH);
    let bytes = match cached {
        Some(b) if fresh => b,
        // stale: try again, else the old one
        old => match fetch(k.z, k.x, k.y, Duration::from_secs(15)) {
            Ok(b) => b,
            Err(e) => old.ok_or(e)?,
        },
    };
    decode(&bytes)
}

/// One tile from the server (also written to the cache).
pub fn fetch(z: u8, x: u32, y: u32, timeout: Duration) -> Result<Vec<u8>, String> {
    let ag: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(crate::USER_AGENT)
        .build()
        .into();
    let mut r = ag
        .get(format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"))
        .call()
        .map_err(|e| net_text(&e))?;
    let b = r.body_mut().with_config().limit(1 << 20).read_to_vec().map_err(|e| net_text(&e))?;
    let p = path(z, x, y);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
        let _ = std::fs::write(&p, &b);
    }
    Ok(b)
}

fn net_text(e: &ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(c) => format!("The map server answered {c}."),
        ureq::Error::Timeout(_) => "The map server did not answer in time.".into(),
        _ => "The map could not be loaded: no connection to the internet?".into(),
    }
}

fn decode(bytes: &[u8]) -> Result<SharedPixelBuffer<Rgba8Pixel>, String> {
    let mut d = png::Decoder::new(bytes);
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; r.output_buffer_size()];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width, info.height);
    let mut px = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let out = px.make_mut_bytes();
    let src = &buf[..info.buffer_size()];
    let n = (w * h) as usize;
    match info.color_type {
        png::ColorType::Rgba => out.copy_from_slice(src),
        png::ColorType::Rgb => (0..n).for_each(|i| {
            out[i * 4..i * 4 + 3].copy_from_slice(&src[i * 3..i * 3 + 3]);
            out[i * 4 + 3] = 255;
        }),
        png::ColorType::GrayscaleAlpha => (0..n).for_each(|i| {
            out[i * 4..i * 4 + 3].fill(src[i * 2]);
            out[i * 4 + 3] = src[i * 2 + 1];
        }),
        png::ColorType::Grayscale => (0..n).for_each(|i| {
            out[i * 4..i * 4 + 3].fill(src[i]);
            out[i * 4 + 3] = 255;
        }),
        png::ColorType::Indexed => return Err("unexpected palette image".into()),
    }
    Ok(px)
}

/// Removes cached tiles older than 90 days (once per start).
fn trim_disk() {
    fn walk(d: &std::path::Path) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p);
            } else if e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|a| a > FRESH * 3)
            {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    walk(&taunus_core::paths::cache_dir().join("tiles"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_png() {
        let mut b = Vec::new();
        {
            let mut e = png::Encoder::new(&mut b, 2, 1);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&[255, 0, 0, 0, 0, 255]).unwrap();
        }
        let px = decode(&b).unwrap();
        assert_eq!(px.as_bytes(), &[255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    #[ignore = "needs the internet"]
    fn live_tile() {
        let b = fetch(0, 0, 0, Duration::from_secs(10)).unwrap();
        assert_eq!(decode(&b).unwrap().width(), 256);
    }
}
