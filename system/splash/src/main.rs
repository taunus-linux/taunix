//! taunus-splash: the boot screen. Started by OpenRC as early as the framebuffer exists; shows the wordmark and a
//! loading bar until the shell is up. Runs as root, writes /dev/fb0 directly (fbcon is unbound so the kernel's and
//! OpenRC's text does not draw over it).
//!
//! The bar follows the boot: the share of OpenRC services (sysinit, boot, default) that have started fills the first
//! 80 %, then it creeps on while labwc and the shell start, and completes when the shell says it is ready
//! (`/tmp/taunus-ready`, written by taunus-shell once the home screen is up).
//!
//! Started by /init before anything else (so first-boot setup and the wait before OpenRC are covered too); the OpenRC
//! service only makes sure one is running. While a task writes a percentage into `/run/taunus-progress` (first-boot
//! setup) the bar shows that instead, and starts over when the file goes. `taunus-splash --update BYTES` follows the
//! writer of a system image (taunus-flash runs it from RAM while the system partition is being overwritten).
//! The picture is turned by the device profile's display.rotation, like the session's.
//!
//! The fill of the bar is kept in /run/taunus-splash.fill: taunus-shell's first surface is a copy of this screen
//! (labwc shows black until a client draws) that goes on from there and fades into the lock screen.
//!
//! `taunus-splash --shot FILE.ppm [PERCENT]` draws one frame (1280x800) into a file: the preview on a PC.
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

const BG: [u8; 3] = [15, 16, 20];
const ACCENT: [u8; 3] = [142, 177, 236];
const READY: &str = "/tmp/taunus-ready";
const PROGRESS: &str = "/run/taunus-progress";
/// The bar as last drawn: the shell's copy of this screen goes on from there once labwc has the screen.
const FILL: &str = "/run/taunus-splash.fill";
/// --shot's picture
const SHOT_W: usize = 1280;
const SHOT_H: usize = 800;
const BAR_W: usize = 360;
const BAR_H: usize = 6;
const WORDMARK: &[u8] = include_bytes!("../assets/wordmark.a8");

/// An alpha bitmap: u16 width, u16 height, then the alpha bytes (assets/gen_labels.py makes the labels).
fn bitmap(b: &'static [u8]) -> (usize, usize, &'static [u8]) {
    let w = u16::from_le_bytes([b[0], b[1]]) as usize;
    let h = u16::from_le_bytes([b[2], b[3]]) as usize;
    (w, h, &b[4..])
}

fn wordmark() -> (usize, usize, &'static [u8]) {
    bitmap(WORDMARK)
}

/// The text under the bar while a job (not the plain boot) is running.
#[derive(Clone, Copy, PartialEq)]
enum Label {
    None,
    Update,
    Setup,
}

impl Label {
    fn lines(self) -> Option<[(usize, usize, &'static [u8]); 2]> {
        match self {
            Label::None => None,
            Label::Update => Some([
                bitmap(include_bytes!("../assets/update_title.a8")),
                bitmap(include_bytes!("../assets/update_note.a8")),
            ]),
            Label::Setup => Some([
                bitmap(include_bytes!("../assets/setup_title.a8")),
                bitmap(include_bytes!("../assets/setup_note.a8")),
            ]),
        }
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

/// Where the bar is on a (lw, lh) screen: (x, y).
fn bar_pos(lw: usize, lh: usize) -> (usize, usize) {
    let (_, wh, _) = wordmark();
    let top = lh.saturating_sub(wh + 56 + BAR_H) / 2;
    (lw.saturating_sub(BAR_W) / 2, top + wh + 56)
}

/// The pixel at (x, y) of the (lw, lh) screen as the user sees it, for a bar `fill` (0..1) full.
fn pixel(x: usize, y: usize, (lw, lh): (usize, usize), fill: f32, label: Label) -> [u8; 3] {
    let (ww, wh, wm) = wordmark();
    if let Some([(tw, th, title), (nw, nh, note)]) = label.lines() {
        let (_, by) = bar_pos(lw, lh);
        let ty = by + BAR_H + 48;
        let ny = ty + th + 6;
        if y >= ty
            && y < ty + th
            && x >= lw.saturating_sub(tw) / 2
            && x < lw.saturating_sub(tw) / 2 + tw
        {
            return mix(
                BG,
                [236, 238, 242],
                title[(y - ty) * tw + (x - lw.saturating_sub(tw) / 2)] as f32 / 255.0,
            );
        }
        if y >= ny
            && y < ny + nh
            && x >= lw.saturating_sub(nw) / 2
            && x < lw.saturating_sub(nw) / 2 + nw
        {
            return mix(
                BG,
                [160, 165, 176],
                note[(y - ny) * nw + (x - lw.saturating_sub(nw) / 2)] as f32 / 255.0,
            );
        }
    }
    let top = lh.saturating_sub(wh + 56 + BAR_H) / 2;
    let (wx, wy) = (lw.saturating_sub(ww) / 2, top);
    if x >= wx && x < wx + ww && y >= wy && y < wy + wh {
        return mix(BG, [236, 238, 242], wm[(y - wy) * ww + (x - wx)] as f32 / 255.0);
    }
    let (bx, by) = bar_pos(lw, lh);
    if y >= by && y < by + BAR_H && x >= bx && x < bx + BAR_W {
        // rounded ends: distance to the capsule
        let r = BAR_H as f32 / 2.0;
        let cx = (x as f32 + 0.5 - bx as f32).clamp(r, BAR_W as f32 - r);
        let d = ((x as f32 + 0.5 - bx as f32 - cx).powi(2)
            + (y as f32 + 0.5 - by as f32 - r).powi(2))
        .sqrt();
        let cover = (r + 0.5 - d).clamp(0.0, 1.0);
        let on = (x - bx) as f32 + 0.5 <= fill * BAR_W as f32;
        let c = if on { ACCENT } else { mix(BG, [255, 255, 255], 0.13) };
        return mix(BG, c, cover);
    }
    BG
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().map(String::as_str) == Some("--shot") {
        let pct: f32 = a.get(2).and_then(|p| p.parse().ok()).unwrap_or(60.0);
        let mut out = format!("P6\n{SHOT_W} {SHOT_H}\n255\n").into_bytes();
        for y in 0..SHOT_H {
            for x in 0..SHOT_W {
                out.extend_from_slice(&pixel(
                    x,
                    y,
                    (SHOT_W, SHOT_H),
                    pct / 100.0,
                    match a.get(3).map(String::as_str) {
                        Some("update") => Label::Update,
                        Some("setup") => Label::Setup,
                        _ => Label::None,
                    },
                ));
            }
        }
        std::fs::write(a.get(1).map(String::as_str).unwrap_or("/tmp/splash.ppm"), out)
            .expect("write");
        return;
    }
    // `--update BYTES`: a system image of that size is being written (taunus-flash)
    let update = (a.first().map(String::as_str) == Some("--update"))
        .then(|| a.get(1).and_then(|n| n.parse().ok()).unwrap_or(1));
    run(update);
}

// ---------------------------------------------------------------- the framebuffer

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Bitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct VarInfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: Bitfield,
    green: Bitfield,
    blue: Bitfield,
    transp: Bitfield,
    rest: [u32; 20],
}
#[repr(C)]
struct FixInfo {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    typ: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

struct Fb {
    fd: std::os::fd::RawFd,
    var: VarInfo,
    map: *mut u8,
    len: usize,
    w: usize,
    h: usize,
    stride: usize,
    bytes: usize,
    shifts: [u32; 3],
    /// the profile's display.rotation (degrees)
    rotation: u16,
}

impl Fb {
    fn open() -> Option<Fb> {
        use std::os::fd::IntoRawFd;
        let f = ["/dev/fb0", "/dev/graphics/fb0"]
            .into_iter()
            .find_map(|p| std::fs::OpenOptions::new().read(true).write(true).open(p).ok())?;
        let fd = f.into_raw_fd();
        let mut v = VarInfo::default();
        let mut x: FixInfo = unsafe { std::mem::zeroed() };
        if unsafe { libc::ioctl(fd, 0x4600, &mut v) } != 0
            || unsafe { libc::ioctl(fd, 0x4602, &mut x) } != 0
        {
            return None;
        }
        let len = x.smem_len as usize;
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if map == libc::MAP_FAILED || v.bits_per_pixel < 24 {
            return None;
        }
        // FBIOBLANK(FB_BLANK_UNBLANK): required on Exynos decon before FBIOPAN_DISPLAY will scan out
        unsafe { libc::ioctl(fd, 0x4611, 0 as libc::c_int) };
        Some(Fb {
            fd,
            var: v,
            map: map as *mut u8,
            len,
            w: v.xres as usize,
            h: v.yres as usize,
            stride: x.line_length as usize,
            bytes: (v.bits_per_pixel / 8) as usize,
            shifts: [v.red.offset, v.green.offset, v.blue.offset],
            rotation: match taunus_device::get() {
                Ok(p) => p.display.rotation,
                Err(e) => {
                    eprintln!("taunus-splash: {e}");
                    0
                }
            },
        })
    }

    /// The screen as the user sees it: the panel turned by the rotation.
    fn size(&self) -> (usize, usize) {
        if self.rotation % 180 == 90 {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        }
    }

    /// Draw the rectangle (x0, y0, w, h) of the screen as the user sees it for `fill`.
    fn draw(&mut self, x0: usize, y0: usize, w: usize, h: usize, fill: f32, label: Label) {
        let (lw, lh) = self.size();
        for ly in y0..(y0 + h).min(lh) {
            for lx in x0..(x0 + w).min(lw) {
                let (fx, fy) = panel_xy(self.rotation, self.w, self.h, lx, ly);
                if fx >= self.w || fy >= self.h {
                    continue;
                }
                let c = pixel(lx, ly, (lw, lh), fill, label);
                let v = (c[0] as u32) << self.shifts[0]
                    | (c[1] as u32) << self.shifts[1]
                    | (c[2] as u32) << self.shifts[2];
                let off = fy * self.stride + fx * self.bytes;
                if off + 4 <= self.len {
                    unsafe { (self.map.add(off) as *mut u32).write_unaligned(v) };
                }
            }
        }
        // FBIOPAN_DISPLAY: triggers panel commit on command-mode DSI framebuffers (harmless no-op elsewhere)
        unsafe { libc::ioctl(self.fd, 0x4606, &self.var) };
    }
}

/// The panel pixel of the user's (lx, ly) on a `w` x `h` panel turned by `rotation` (the wl_output transform:
/// 270 shows a portrait panel's picture on its side the way labwc does).
fn panel_xy(rotation: u16, w: usize, h: usize, lx: usize, ly: usize) -> (usize, usize) {
    match rotation {
        90 => (ly, h.wrapping_sub(1 + lx)),
        180 => (w.wrapping_sub(1 + lx), h.wrapping_sub(1 + ly)),
        270 => (w.wrapping_sub(1 + ly), lx),
        _ => (lx, ly),
    }
}

/// Stop the text console drawing on the screen.
fn quiet_console() {
    if let Ok(rd) = std::fs::read_dir("/sys/class/vtconsole") {
        for e in rd.flatten() {
            let name = std::fs::read_to_string(e.path().join("name")).unwrap_or_default();
            if name.contains("frame buffer") {
                let _ = std::fs::write(e.path().join("bind"), "0");
            }
        }
    }
    let _ = std::fs::write("/proc/sys/kernel/printk", "1 1 1 1");
}

// ---------------------------------------------------------------- progress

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

/// Where the bar is heading: the services up to 80 %, then 20 % more over the next 20 s while the session starts,
/// never quite complete until the shell says so.
fn target(up: f32, since_services_done: Option<Duration>) -> f32 {
    let base = 0.8 * up.clamp(0.0, 1.0);
    match since_services_done {
        Some(t) => base + 0.18 * (1.0 - (-t.as_secs_f32() / 8.0).exp()),
        None => base,
    }
}

/// Bytes written so far and read back so far by the update's second phase: taunus-flash writes "WRITTEN READ"
/// into /run/taunus-flash.io.
fn update_io() -> Option<(u64, u64)> {
    let t = std::fs::read_to_string("/run/taunus-flash.io").ok()?;
    let mut w = t.split_whitespace().map(|v| v.parse::<u64>().ok());
    Some((w.next()??, w.next()??))
}

/// Where the bar is during an update of `size` bytes: writing is the first half, checking what was written the second.
fn update_progress(size: u64, shown: f32) -> f32 {
    let f = |n: u64| (n as f32 / size.max(1) as f32).clamp(0.0, 1.0);
    match update_io() {
        Some((_, r)) if r > 0 => 0.5 + 0.5 * f(r),
        Some((w, _)) => 0.5 * f(w),
        None => shown,
    }
}

/// A task that reports its progress itself (first-boot setup): `echo 40 > /run/taunus-progress`, removed when done.
fn progress_file() -> Option<f32> {
    let v: f32 = std::fs::read_to_string(PROGRESS).ok()?.trim().parse().ok()?;
    Some((v / 100.0).clamp(0.0, 1.0))
}

#[derive(PartialEq, Clone, Copy)]
enum Source {
    Services,
    Task,
    Update,
}

/// `update`: Some(bytes of the image) while a system update is being written (the bar follows the writer).
fn run(update: Option<u64>) {
    // started from /init, the display driver may still be coming up
    let mut fb = None;
    for _ in 0..100 {
        fb = Fb::open();
        if fb.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let Some(mut fb) = fb else {
        eprintln!("taunus-splash: no framebuffer");
        return;
    };
    quiet_console();
    let _ = std::io::stderr().flush();
    // a ready mark from an earlier boot (or session) is not this boot's
    if update.is_none() {
        let _ = std::fs::remove_file(READY);
    }
    let (lw, lh) = fb.size();
    fb.draw(0, 0, lw, lh, 0.0, if update.is_some() { Label::Update } else { Label::None });
    let started = Instant::now();
    let (bx, by) = bar_pos(lw, lh);
    let mut shown = 0.0f32;
    let mut done_at: Option<Instant> = None;
    let mut source = if update.is_some() { Source::Update } else { Source::Services };
    let limit = Duration::from_secs(if update.is_some() { 3600 } else { 900 });
    let mut last_drawn = -1.0f32;
    let mut label = if update.is_some() { Label::Update } else { Label::None };
    while started.elapsed() < limit {
        let ready = update.is_none() && Path::new(READY).exists();
        let (src, goal) = match (update, progress_file()) {
            (Some(size), _) => (Source::Update, update_progress(size, shown)),
            (None, Some(p)) => (Source::Task, p),
            (None, None) => {
                let up = services_up();
                if up >= 0.999 && done_at.is_none() {
                    done_at = Some(Instant::now());
                }
                (
                    Source::Services,
                    if ready { 1.0 } else { target(up, done_at.map(|t| t.elapsed())) },
                )
            }
        };
        // another job took over the bar (first-boot setup finished, the services start): it starts over
        if src != source {
            source = src;
            shown = 0.0;
            last_drawn = -1.0;
            label = if src == Source::Task { Label::Setup } else { Label::None };
            fb.draw(0, 0, lw, lh, 0.0, label);
        }
        // the bar only moves forward, smoothly
        shown = shown.max(shown + (goal - shown) * 0.12);
        if ready && shown > 0.995 {
            shown = 1.0;
        }
        if (shown - last_drawn).abs() > 0.0005 || last_drawn < 0.0 {
            fb.draw(bx.saturating_sub(2), by.saturating_sub(2), BAR_W + 4, BAR_H + 4, shown, label);
            last_drawn = shown;
            if source == Source::Services {
                let _ = std::fs::write(FILL, format!("{shown:.4}"));
            }
        }
        // only the boot ends the screen (a task or an update at 100 % is followed by what comes next)
        if shown >= 1.0 && source == Source::Services {
            std::thread::sleep(Duration::from_millis(350));
            return;
        }
        std::thread::sleep(Duration::from_millis(if update.is_some() { 250 } else { 60 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_cover_the_panel() {
        // an 800x1280 panel: every user pixel lands on its own panel pixel
        for rot in [0u16, 90, 180, 270] {
            let (w, h) = (8, 12);
            let (lw, lh) = if rot % 180 == 90 { (h, w) } else { (w, h) };
            let mut seen = vec![false; w * h];
            for ly in 0..lh {
                for lx in 0..lw {
                    let (x, y) = panel_xy(rot, w, h, lx, ly);
                    assert!(x < w && y < h, "{rot}: {lx},{ly} -> {x},{y}");
                    assert!(!std::mem::replace(&mut seen[y * w + x], true));
                }
            }
        }
        // what athena always did: (lx, ly) -> (W-1-ly, lx)
        assert_eq!(panel_xy(270, 800, 1280, 0, 0), (799, 0));
        assert_eq!(panel_xy(270, 800, 1280, 1279, 799), (0, 1279));
    }
}
