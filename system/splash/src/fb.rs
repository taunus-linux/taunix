//! The framebuffer: opening it, drawing the screen onto the turned panel, silencing the console.
use crate::screen::{pixel, Label};
use std::io;
use std::path::Path;

const FBIOGET_VSCREENINFO: libc::Ioctl = 0x4600;
const FBIOGET_FSCREENINFO: libc::Ioctl = 0x4602;
const FBIOPAN_DISPLAY: libc::Ioctl = 0x4606;
const FBIOBLANK: libc::Ioctl = 0x4611;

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

pub struct Fb {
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
    /// Err says what failed; the display driver may still be coming up, so callers retry.
    pub fn open() -> Result<Fb, String> {
        use std::os::fd::IntoRawFd;
        let open = |p| std::fs::OpenOptions::new().read(true).write(true).open(p);
        let f = open("/dev/fb0")
            .or_else(|_| open("/dev/graphics/fb0"))
            .map_err(|e| format!("open: {e}"))?;
        let fd = f.into_raw_fd();
        let mut var = VarInfo::default();
        let mut fix: FixInfo = unsafe { std::mem::zeroed() };
        if unsafe { libc::ioctl(fd, FBIOGET_VSCREENINFO, &mut var) } != 0
            || unsafe { libc::ioctl(fd, FBIOGET_FSCREENINFO, &mut fix) } != 0
        {
            return Err(format!("screen info: {}", io::Error::last_os_error()));
        }
        let len = fix.smem_len as usize;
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
        if map == libc::MAP_FAILED {
            return Err(format!("mmap: {}", io::Error::last_os_error()));
        }
        if var.bits_per_pixel < 24 {
            return Err(format!("unsupported depth: {} bits", var.bits_per_pixel));
        }
        // FB_BLANK_UNBLANK: required on Exynos decon before FBIOPAN_DISPLAY will scan out
        unsafe { libc::ioctl(fd, FBIOBLANK, 0 as libc::c_int) };
        Ok(Fb {
            fd,
            var,
            map: map as *mut u8,
            len,
            w: var.xres as usize,
            h: var.yres as usize,
            stride: fix.line_length as usize,
            bytes: (var.bits_per_pixel / 8) as usize,
            shifts: [var.red.offset, var.green.offset, var.blue.offset],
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
    pub fn size(&self) -> (usize, usize) {
        if self.rotation % 180 == 90 {
            (self.h, self.w)
        } else {
            (self.w, self.h)
        }
    }

    /// Draw the rectangle (x0, y0, w, h) of the screen as the user sees it for `fill`.
    pub fn draw(&mut self, x0: usize, y0: usize, w: usize, h: usize, fill: f32, label: Label) {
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
        // FBIOPAN_DISPLAY: triggers panel commit on command-mode DSI framebuffers (harmless no-op
        // elsewhere)
        unsafe { libc::ioctl(self.fd, FBIOPAN_DISPLAY, &self.var) };
    }
}

/// The panel pixel of the user's (lx, ly) on a `w` x `h` panel turned by `rotation` (the wl_output
/// transform: 270 shows a portrait panel's picture on its side the way labwc does).
fn panel_xy(rotation: u16, w: usize, h: usize, lx: usize, ly: usize) -> (usize, usize) {
    match rotation {
        90 => (ly, h.wrapping_sub(1 + lx)),
        180 => (w.wrapping_sub(1 + lx), h.wrapping_sub(1 + ly)),
        270 => (w.wrapping_sub(1 + ly), lx),
        _ => (lx, ly),
    }
}

/// Stop the text console drawing on the screen.
pub fn quiet_console() {
    for e in unbind_consoles(Path::new("/sys/class/vtconsole")) {
        eprintln!("taunus-splash: {e}");
    }
    if let Err(e) = std::fs::write("/proc/sys/kernel/printk", "1 1 1 1") {
        eprintln!("taunus-splash: quieting the kernel log: {e}");
    }
}

/// Unbind the framebuffer consoles listed in `dir`; returns what went wrong.
fn unbind_consoles(dir: &Path) -> Vec<String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        // a kernel without virtual terminals has no console to unbind
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => return vec![format!("{}: {e}", dir.display())],
    };
    let mut errors = Vec::new();
    for entry in entries.flatten() {
        let name = std::fs::read_to_string(entry.path().join("name")).unwrap_or_default();
        if !name.contains("frame buffer") {
            continue;
        }
        if let Err(e) = std::fs::write(entry.path().join("bind"), "0") {
            errors.push(format!("unbinding {}: {e}", entry.path().display()));
        }
    }
    errors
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

    #[test]
    fn a_console_that_cannot_be_unbound_is_reported() {
        let dir = std::env::temp_dir().join(format!("splash-vtcon-{}", std::process::id()));
        // `bind` is a directory, so writing it fails
        std::fs::create_dir_all(dir.join("vtcon1/bind")).unwrap();
        std::fs::write(dir.join("vtcon1/name"), "(M) frame buffer device").unwrap();
        let errors = unbind_consoles(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(unbind_consoles(&dir).is_empty(), "a missing directory is not an error");
    }
}
