//! The few V4L2 calls a raw capture needs: sub-device pad formats and controls, a multi-planar MMAP stream.
//! Struct layouts as in linux/videodev2.h and linux/v4l2-subdev.h on 64-bit Linux.
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

const fn iowr(nr: u32, size: usize) -> libc::c_ulong {
    ((3u32 << 30) | ((size as u32) << 16) | ((b'V' as u32) << 8) | nr) as libc::c_ulong
}
const fn iow(nr: u32, size: usize) -> libc::c_ulong {
    ((1u32 << 30) | ((size as u32) << 16) | ((b'V' as u32) << 8) | nr) as libc::c_ulong
}

const VIDIOC_S_FMT: libc::c_ulong = iowr(5, std::mem::size_of::<Format>());
const VIDIOC_REQBUFS: libc::c_ulong = iowr(8, std::mem::size_of::<RequestBuffers>());
const VIDIOC_QUERYBUF: libc::c_ulong = iowr(9, std::mem::size_of::<Buffer>());
const VIDIOC_QBUF: libc::c_ulong = iowr(15, std::mem::size_of::<Buffer>());
const VIDIOC_DQBUF: libc::c_ulong = iowr(17, std::mem::size_of::<Buffer>());
const VIDIOC_STREAMON: libc::c_ulong = iow(18, 4);
const VIDIOC_STREAMOFF: libc::c_ulong = iow(19, 4);
const VIDIOC_G_CTRL: libc::c_ulong = iowr(27, 8);
const VIDIOC_S_CTRL: libc::c_ulong = iowr(28, 8);
const VIDIOC_QUERYCTRL: libc::c_ulong = iowr(36, std::mem::size_of::<QueryCtrl>());
const VIDIOC_SUBDEV_S_FMT: libc::c_ulong = iowr(5, std::mem::size_of::<SubdevFormat>());

const CAPTURE_MPLANE: u32 = 9;
const MEMORY_MMAP: u32 = 1;
const SUBDEV_ACTIVE: u32 = 1;
/// MEDIA_BUS_FMT_S????10_1X10 for each colour order
pub fn bus_code(bayer: &str) -> Option<u32> {
    Some(match bayer {
        "BGGR" => 0x3007,
        "GBRG" => 0x300e,
        "GRBG" => 0x300a,
        "RGGB" => 0x300f,
        _ => return None,
    })
}
/// 10-bit packed Bayer (4 pixels in 5 bytes) for each colour order: pBAA pGAA pgAA pRAA
pub fn packed_fourcc(bayer: &str) -> Option<u32> {
    let f = |s: &[u8; 4]| u32::from_le_bytes(*s);
    Some(match bayer {
        "BGGR" => f(b"pBAA"),
        "GBRG" => f(b"pGAA"),
        "GRBG" => f(b"pgAA"),
        "RGGB" => f(b"pRAA"),
        _ => return None,
    })
}

pub const CID_EXPOSURE: u32 = 0x0098_0911;
pub const CID_ANALOGUE_GAIN: u32 = 0x009e_0903;

#[repr(C)]
#[derive(Clone, Copy)]
struct PlaneFormat {
    sizeimage: u32,
    bytesperline: u32,
    reserved: [u16; 6],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PixFormatMplane {
    width: u32,
    height: u32,
    pixelformat: u32,
    field: u32,
    colorspace: u32,
    plane_fmt: [PlaneFormat; 8],
    num_planes: u8,
    flags: u8,
    ycbcr_enc: u8,
    quantization: u8,
    xfer_func: u8,
    reserved: [u8; 7],
}

#[repr(C)]
union FormatUnion {
    pix_mp: PixFormatMplane,
    raw: [u8; 200],
    _align: [u64; 25],
}

#[repr(C)]
struct Format {
    type_: u32,
    fmt: FormatUnion,
}

#[repr(C)]
struct RequestBuffers {
    count: u32,
    type_: u32,
    memory: u32,
    capabilities: u32,
    flags: u8,
    reserved: [u8; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Plane {
    bytesused: u32,
    length: u32,
    m: u64, // mem_offset (u32) / userptr / fd
    data_offset: u32,
    reserved: [u32; 11],
}

#[repr(C)]
struct Buffer {
    index: u32,
    type_: u32,
    bytesused: u32,
    flags: u32,
    field: u32,
    timestamp: libc::timeval,
    timecode: [u32; 4],
    sequence: u32,
    memory: u32,
    m: u64, // offset / userptr / planes pointer / fd
    length: u32,
    reserved2: u32,
    request_fd: u32,
}

#[repr(C)]
struct MbusFrameFmt {
    width: u32,
    height: u32,
    code: u32,
    field: u32,
    colorspace: u32,
    ycbcr_enc: u16,
    quantization: u16,
    xfer_func: u16,
    flags: u16,
    reserved: [u16; 10],
}

#[repr(C)]
struct SubdevFormat {
    which: u32,
    pad: u32,
    format: MbusFrameFmt,
    stream: u32,
    reserved: [u32; 7],
}

#[repr(C)]
struct Control {
    id: u32,
    value: i32,
}

#[repr(C)]
struct QueryCtrl {
    id: u32,
    type_: u32,
    name: [u8; 32],
    minimum: i32,
    maximum: i32,
    step: i32,
    default_value: i32,
    flags: u32,
    reserved: [u32; 2],
}

fn zeroed<T>() -> T {
    unsafe { std::mem::zeroed() }
}

fn ioctl<T>(f: &File, req: libc::c_ulong, arg: &mut T) -> std::io::Result<()> {
    loop {
        if unsafe { libc::ioctl(f.as_raw_fd(), req as _, arg as *mut T) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

fn open(path: &Path) -> Result<File, String> {
    // std opens with O_CLOEXEC
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The /dev node of the video4linux device (video* or v4l-subdev*) called `name`.
pub fn node_named(sys: &Path, prefix: &str, name: &str) -> Option<PathBuf> {
    let mut found: Vec<_> = std::fs::read_dir(sys)
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .filter(|e| std::fs::read_to_string(e.path().join("name")).is_ok_and(|n| n.trim() == name))
        .map(|e| PathBuf::from("/dev").join(e.file_name()))
        .collect();
    found.sort();
    found.into_iter().next()
}

/// A sub-device: one entity of the pipeline (sensor, receiver).
pub struct Subdev {
    file: File,
}

impl Subdev {
    pub fn open(path: &Path) -> Result<Subdev, String> {
        Ok(Subdev { file: open(path)? })
    }

    pub fn set_format(&self, pad: u32, width: u32, height: u32, code: u32) -> Result<(), String> {
        let mut f: SubdevFormat = zeroed();
        f.which = SUBDEV_ACTIVE;
        f.pad = pad;
        f.format.width = width;
        f.format.height = height;
        f.format.code = code;
        ioctl(&self.file, VIDIOC_SUBDEV_S_FMT, &mut f)
            .map_err(|e| format!("pad {pad} format: {e}"))?;
        if (f.format.width, f.format.height, f.format.code) != (width, height, code) {
            return Err(format!(
                "pad {pad} took {}x{} code {:#x}",
                f.format.width, f.format.height, f.format.code
            ));
        }
        Ok(())
    }

    /// (minimum, maximum, default) of a control, None when the device has none.
    pub fn range(&self, id: u32) -> Option<(i32, i32, i32)> {
        let mut q: QueryCtrl = zeroed();
        q.id = id;
        ioctl(&self.file, VIDIOC_QUERYCTRL, &mut q).ok()?;
        Some((q.minimum, q.maximum, q.default_value))
    }

    pub fn get(&self, id: u32) -> Option<i32> {
        let mut c = Control { id, value: 0 };
        ioctl(&self.file, VIDIOC_G_CTRL, &mut c).ok()?;
        Some(c.value)
    }

    pub fn set(&self, id: u32, value: i32) -> std::io::Result<()> {
        let mut c = Control { id, value };
        ioctl(&self.file, VIDIOC_S_CTRL, &mut c)
    }
}

struct Mapped {
    ptr: *mut u8,
    len: usize,
}

/// A capture node streaming into kernel buffers mapped here.
pub struct Stream {
    file: File,
    bufs: Vec<Mapped>,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    on: bool,
}

/// A filled buffer, handed back to the driver when dropped.
pub struct Frame<'a> {
    stream: &'a Stream,
    index: u32,
    pub data: &'a [u8],
    pub sequence: u32,
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        let _ = self.stream.queue(self.index);
    }
}

impl Stream {
    pub fn open(
        path: &Path,
        width: u32,
        height: u32,
        fourcc: u32,
        count: u32,
    ) -> Result<Stream, String> {
        let file = open(path)?;
        let mut f: Format = zeroed();
        f.type_ = CAPTURE_MPLANE;
        // writing a union field is safe
        f.fmt.pix_mp.width = width;
        f.fmt.pix_mp.height = height;
        f.fmt.pix_mp.pixelformat = fourcc;
        f.fmt.pix_mp.num_planes = 1;
        ioctl(&file, VIDIOC_S_FMT, &mut f).map_err(|e| format!("capture format: {e}"))?;
        let p = unsafe { f.fmt.pix_mp };
        if (p.width, p.height, p.pixelformat) != (width, height, fourcc) {
            return Err(format!("capture took {}x{} {:#x}", p.width, p.height, p.pixelformat));
        }
        let stride = p.plane_fmt[0].bytesperline;
        let mut rb = RequestBuffers {
            count,
            type_: CAPTURE_MPLANE,
            memory: MEMORY_MMAP,
            capabilities: 0,
            flags: 0,
            reserved: [0; 3],
        };
        ioctl(&file, VIDIOC_REQBUFS, &mut rb).map_err(|e| format!("buffers: {e}"))?;
        let mut s = Stream { file, bufs: Vec::new(), width, height, stride, on: false };
        for i in 0..rb.count {
            let mut plane: Plane = zeroed();
            let mut b: Buffer = zeroed();
            b.index = i;
            b.type_ = CAPTURE_MPLANE;
            b.memory = MEMORY_MMAP;
            b.m = &mut plane as *mut Plane as u64;
            b.length = 1;
            ioctl(&s.file, VIDIOC_QUERYBUF, &mut b).map_err(|e| format!("buffer {i}: {e}"))?;
            let len = plane.length as usize;
            let ptr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ,
                    libc::MAP_SHARED,
                    s.file.as_raw_fd(),
                    (plane.m & 0xffff_ffff) as libc::off_t,
                )
            };
            if ptr == libc::MAP_FAILED {
                return Err(format!("map buffer {i}: {}", std::io::Error::last_os_error()));
            }
            s.bufs.push(Mapped { ptr: ptr as *mut u8, len });
            s.queue(i).map_err(|e| format!("queue {i}: {e}"))?;
        }
        let mut t = CAPTURE_MPLANE as i32;
        ioctl(&s.file, VIDIOC_STREAMON, &mut t).map_err(|e| format!("stream on: {e}"))?;
        s.on = true;
        Ok(s)
    }

    fn queue(&self, index: u32) -> std::io::Result<()> {
        let mut plane: Plane = zeroed();
        let mut b: Buffer = zeroed();
        b.index = index;
        b.type_ = CAPTURE_MPLANE;
        b.memory = MEMORY_MMAP;
        b.m = &mut plane as *mut Plane as u64;
        b.length = 1;
        ioctl(&self.file, VIDIOC_QBUF, &mut b)
    }

    /// The next frame, or None after `timeout_ms` without one.
    pub fn next(&self, timeout_ms: i32) -> Result<Option<Frame<'_>>, String> {
        let mut pfd = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let n = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            return if e.kind() == std::io::ErrorKind::Interrupted {
                Ok(None)
            } else {
                Err(format!("poll: {e}"))
            };
        }
        if n == 0 {
            return Ok(None);
        }
        let mut plane: Plane = zeroed();
        let mut b: Buffer = zeroed();
        b.type_ = CAPTURE_MPLANE;
        b.memory = MEMORY_MMAP;
        b.m = &mut plane as *mut Plane as u64;
        b.length = 1;
        ioctl(&self.file, VIDIOC_DQBUF, &mut b).map_err(|e| format!("frame: {e}"))?;
        let m = self.bufs.get(b.index as usize).ok_or("frame: unknown buffer")?;
        let used = (plane.bytesused as usize).min(m.len);
        let data = unsafe { std::slice::from_raw_parts(m.ptr, used) };
        Ok(Some(Frame { stream: self, index: b.index, data, sequence: b.sequence }))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if self.on {
            let mut t = CAPTURE_MPLANE as i32;
            let _ = ioctl(&self.file, VIDIOC_STREAMOFF, &mut t);
        }
        for m in &self.bufs {
            unsafe { libc::munmap(m.ptr as *mut libc::c_void, m.len) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_the_kernel() {
        assert_eq!(std::mem::size_of::<Format>(), 208);
        assert_eq!(std::mem::size_of::<PixFormatMplane>(), 192);
        assert_eq!(std::mem::size_of::<RequestBuffers>(), 20);
        assert_eq!(std::mem::size_of::<Plane>(), 64);
        assert_eq!(std::mem::size_of::<Buffer>(), 88);
        assert_eq!(std::mem::size_of::<SubdevFormat>(), 88);
        assert_eq!(std::mem::size_of::<QueryCtrl>(), 68);
        assert_eq!(VIDIOC_S_FMT, 0xc0d0_5605);
        assert_eq!(VIDIOC_DQBUF, 0xc058_5611);
        assert_eq!(VIDIOC_SUBDEV_S_FMT, 0xc058_5605);
        assert_eq!(VIDIOC_STREAMON, 0x4004_5612);
        assert_eq!(packed_fourcc("BGGR"), Some(u32::from_le_bytes(*b"pBAA")));
    }
}
