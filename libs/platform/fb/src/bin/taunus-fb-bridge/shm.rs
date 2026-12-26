//! A memfd-backed `wl_shm` buffer the compositor copies screen frames into.
use crate::capture::State;
use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use wayland_client::protocol::{wl_buffer, wl_shm, wl_shm_pool};
use wayland_client::QueueHandle;

pub struct ShmBuf {
    _fd: OwnedFd,
    map: *mut u8,
    len: usize,
    _pool: wl_shm_pool::WlShmPool,
    pub buffer: wl_buffer::WlBuffer,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: wl_shm::Format,
    pub bgr: bool,
}

impl ShmBuf {
    pub fn new(
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<State>,
        width: u32,
        height: u32,
        stride: u32,
        format: wl_shm::Format,
        bgr: bool,
    ) -> io::Result<Self> {
        let len = (stride as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let raw = unsafe {
            libc::syscall(libc::SYS_memfd_create, c"taunus-fb".as_ptr(), libc::MFD_CLOEXEC) as i32
        };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len as libc::off_t) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if map == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
        let buffer =
            pool.create_buffer(0, width as i32, height as i32, stride as i32, format, qh, ());
        Ok(Self {
            _fd: fd,
            map: map as *mut u8,
            len,
            _pool: pool,
            buffer,
            width,
            height,
            stride,
            format,
            bgr,
        })
    }

    pub fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.map, self.len) }
    }
}

impl Drop for ShmBuf {
    fn drop(&mut self) {
        self.buffer.destroy();
        self._pool.destroy();
        unsafe { libc::munmap(self.map as *mut libc::c_void, self.len) };
    }
}
