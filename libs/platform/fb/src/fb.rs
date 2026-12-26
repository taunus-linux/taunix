//! Linux framebuffer (/dev/fb0 or /dev/graphics/fb0) with rotation from taunus-device.
use slint::Rgb8Pixel;
use std::os::fd::{IntoRawFd, RawFd};
use std::path::Path;

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;
const FBIOPAN_DISPLAY: libc::c_ulong = 0x4606;
const FBIOBLANK: libc::c_ulong = 0x4611;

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

pub struct Framebuffer {
    fd: RawFd,
    var: VarInfo,
    map: *mut u8,
    len: usize,
    pub panel_w: usize,
    pub panel_h: usize,
    stride: usize,
    bytes: usize,
    shifts: [u32; 3],
    pub rotation: u16,
    pan_failed: bool,
}

impl Framebuffer {
    pub fn exists() -> bool {
        Path::new("/dev/fb0").exists() || Path::new("/dev/graphics/fb0").exists()
    }

    pub fn open() -> Result<Self, String> {
        let f = ["/dev/fb0", "/dev/graphics/fb0"]
            .into_iter()
            .find_map(|p| std::fs::OpenOptions::new().read(true).write(true).open(p).ok())
            .ok_or_else(|| "cannot open /dev/fb0 or /dev/graphics/fb0".to_string())?;
        let fd = f.into_raw_fd();
        let mut v = VarInfo::default();
        let mut x: FixInfo = unsafe { std::mem::zeroed() };
        if unsafe { libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut v) } != 0
            || unsafe { libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut x) } != 0
        {
            unsafe { libc::close(fd) };
            return Err("fbdev ioctl failed".into());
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
            unsafe { libc::close(fd) };
            return Err(format!("fbdev mmap failed or unsupported bpp {}", v.bits_per_pixel));
        }
        // Required on Exynos decon before FBIOPAN_DISPLAY will scan out.
        if let Err(e) = check(unsafe { libc::ioctl(fd, FBIOBLANK as _, 0 as libc::c_int) }) {
            eprintln!("taunus-fb: unblank failed: {e}");
        }
        let rotation = taunus_device::get().map(|p| p.display.rotation).unwrap_or(0);
        Ok(Self {
            fd,
            var: v,
            map: map as *mut u8,
            len,
            panel_w: v.xres as usize,
            panel_h: v.yres as usize,
            stride: x.line_length as usize,
            bytes: (v.bits_per_pixel / 8) as usize,
            shifts: [v.red.offset, v.green.offset, v.blue.offset],
            rotation,
            pan_failed: false,
        })
    }

    /// Screen size as the user sees it (after `display.rotation`).
    pub fn logical_size(&self) -> (usize, usize) {
        if self.rotation % 180 == 90 {
            (self.panel_h, self.panel_w)
        } else {
            (self.panel_w, self.panel_h)
        }
    }

    /// Blit `rect` (x, y, w, h) from the logical `pixels` buffer (stride = `lw`) and commit.
    pub fn present(&mut self, pixels: &[Rgb8Pixel], rect: (usize, usize, usize, usize)) {
        let (lw, lh) = self.logical_size();
        let (x0, y0, rw, rh) = rect;
        let x1 = (x0 + rw).min(lw);
        let y1 = (y0 + rh).min(lh);
        let [sr, sg, sb] = self.shifts;
        for ly in y0..y1 {
            let row = ly * lw;
            for lx in x0..x1 {
                let p = pixels[row + lx];
                let v = (p.r as u32) << sr | (p.g as u32) << sg | (p.b as u32) << sb;
                let (fx, fy) = panel_xy(self.rotation, self.panel_w, self.panel_h, lx, ly);
                let off = fy * self.stride + fx * self.bytes;
                if off + 4 <= self.len {
                    unsafe { (self.map.add(off) as *mut u32).write_unaligned(v) };
                }
            }
        }
        self.commit();
    }

    /// Ask the driver to scan out the mapping. Logs the first failure only: this runs per frame.
    fn commit(&mut self) {
        let rc = unsafe { libc::ioctl(self.fd, FBIOPAN_DISPLAY as _, &self.var) };
        if let Err(e) = check(rc) {
            if !std::mem::replace(&mut self.pan_failed, true) {
                eprintln!("taunus-fb: FBIOPAN_DISPLAY failed: {e}");
            }
        }
    }

    /// Blit a 32-bit Wayland shm buffer (`sw`×`sh`, `stride` bytes/row), scaled to the full
    /// logical screen.
    /// `bgr`: true for ARGB8888/XRGB8888 (bytes B,G,R,X in little-endian),
    /// false for ABGR8888/XBGR8888 (R,G,B,X).
    pub fn present_shm(&mut self, src: &[u8], sw: usize, sh: usize, stride: usize, bgr: bool) {
        if sw == 0 || sh == 0 {
            return;
        }
        let (lw, lh) = self.logical_size();
        let [sr, sg, sb] = self.shifts;
        let x_map: Vec<usize> = (0..lw).map(|lx| (lx * sw / lw) * 4).collect();
        for ly in 0..lh {
            let sy = ly * sh / lh;
            let row_off = sy * stride;
            if row_off + sw * 4 > src.len() {
                break;
            }
            let row = &src[row_off..];
            for (lx, &sx_off) in x_map.iter().enumerate() {
                let (r, g, b) = if bgr {
                    (row[sx_off + 2], row[sx_off + 1], row[sx_off])
                } else {
                    (row[sx_off], row[sx_off + 1], row[sx_off + 2])
                };
                let v = (r as u32) << sr | (g as u32) << sg | (b as u32) << sb;
                let (fx, fy) = panel_xy(self.rotation, self.panel_w, self.panel_h, lx, ly);
                let off = fy * self.stride + fx * self.bytes;
                if off + 4 <= self.len {
                    unsafe { (self.map.add(off) as *mut u32).write_unaligned(v) };
                }
            }
        }
        self.commit();
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.map as *mut libc::c_void, self.len);
            libc::close(self.fd);
        }
    }
}

/// Logical (user) pixel -> physical panel pixel (matches taunus-splash and wl_output transform).
pub fn panel_xy(rotation: u16, w: usize, h: usize, lx: usize, ly: usize) -> (usize, usize) {
    match rotation {
        90 => (ly, h.wrapping_sub(1 + lx)),
        180 => (w.wrapping_sub(1 + lx), h.wrapping_sub(1 + ly)),
        270 => (w.wrapping_sub(1 + ly), lx),
        _ => (lx, ly),
    }
}

/// Physical panel pixel -> logical (user) pixel (exact inverse of `panel_xy`).
pub fn logical_xy(rotation: u16, w: usize, h: usize, fx: usize, fy: usize) -> (usize, usize) {
    match rotation {
        90 => (h.wrapping_sub(1 + fy), fx),
        180 => (w.wrapping_sub(1 + fx), h.wrapping_sub(1 + fy)),
        270 => (fy, w.wrapping_sub(1 + fx)),
        _ => (fx, fy),
    }
}

/// The result of a libc call that returns 0 on success and sets `errno` otherwise.
fn check(rc: libc::c_int) -> std::io::Result<()> {
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Unbind the kernel's framebuffer console so it stops drawing over us.
pub fn quiet_console() {
    for e in unbind_consoles(Path::new("/sys/class/vtconsole")) {
        eprintln!("taunus-fb: {e}");
    }
}

/// Returns what failed; a missing `dir` means there is no console to unbind.
fn unbind_consoles(dir: &Path) -> Vec<String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => return vec![format!("cannot list {}: {e}", dir.display())],
    };
    let mut failures = Vec::new();
    for console in entries.flatten().map(|e| e.path()) {
        let name = std::fs::read_to_string(console.join("name")).unwrap_or_default();
        if !name.contains("frame buffer") {
            continue;
        }
        if let Err(e) = std::fs::write(console.join("bind"), "0") {
            failures.push(format!("cannot unbind {}: {e}", console.display()));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_roundtrip() {
        let (w, h) = (12, 20);
        for rot in [0u16, 90, 180, 270] {
            let (lw, lh) = if rot % 180 == 90 { (h, w) } else { (w, h) };
            for ly in 0..lh {
                for lx in 0..lw {
                    let (fx, fy) = panel_xy(rot, w, h, lx, ly);
                    assert!(fx < w && fy < h);
                    assert_eq!(logical_xy(rot, w, h, fx, fy), (lx, ly));
                }
            }
        }
    }

    #[test]
    fn a_console_that_cannot_be_unbound_is_reported() {
        let dir = std::env::temp_dir().join(format!("taunus-fb-vt-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("vtcon0/bind")).unwrap();
        std::fs::write(dir.join("vtcon0/name"), "(M) frame buffer device\n").unwrap();
        let failures = unbind_consoles(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(unbind_consoles(&dir).is_empty());
    }
}
