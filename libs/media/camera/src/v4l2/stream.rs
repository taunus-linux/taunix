//! A multi-planar MMAP capture stream.
use super::abi::*;
use super::subdev::open;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;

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
        if let Err(e) = self.stream.queue(self.index) {
            eprintln!("taunus-camera: requeue buffer {}: {e}", self.index);
        }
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
