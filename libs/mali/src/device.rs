//! The kbase device: open `/dev/mali0`, version handshake, property query,
//! GPU/CPU shared memory and job submission.
//!
//! The flow mirrors what Mesa's panloader did against kbase: open the device,
//! check the base version, allocate SAME_VA-able regions through
//! KBASE_IOCTL_MEM_ALLOC and mmap them, then submit atoms and read
//! completion events from the fd.

use std::io;
use std::mem::size_of;
use std::os::fd::{AsFd, AsRawFd};
use std::ptr::NonNull;
use std::time::Duration;

use crate::base::{AtomV2, EventV2};
use crate::ioctl as k;
use crate::props::GpuProps;

/// UK version this crate speaks (jm/mali_kbase_jm_ioctl.h, r38p1).
const BASE_UK_VERSION_MAJOR: u16 = 11;
const BASE_UK_VERSION_MINOR: u16 = 35;

const PAGE_SIZE: usize = 4096;

pub struct Device {
    fd: std::fs::File,
    /// The negotiated base version from the open handshake. VERSION_CHECK is
    /// one-shot: the kernel refuses a second call with EPERM.
    base: (u16, u16),
}

impl Device {
    pub fn open() -> io::Result<Self> {
        Self::open_at("/dev/mali0")
    }

    /// The path differs on some devices (Android also had /dev/mali); the
    /// device profile decides where it is.
    ///
    /// Does the required setup sequence: VERSION_CHECK first (a setup-phase
    /// ioctl), then SET_FLAGS, which creates the kernel context — every other
    /// ioctl fails with EPERM until then.
    pub fn open_at(path: &str) -> io::Result<Self> {
        let fd = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        let mut dev = Self { fd, base: (0, 0) };
        dev.base = dev.version_check()?;
        dev.set_flags(0)?;
        Ok(dev)
    }

    /// The base version negotiated during open.
    pub fn base_version(&self) -> (u16, u16) {
        self.base
    }

    /// The kbase fd, for poll()ing completion events or mmap'ing cookies.
    pub fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// KBASE_IOCTL_SET_FLAGS: create the kernel context with base context
    /// flags (kernel-allowed flags only: system-monitor and MMU group bits).
    pub fn set_flags(&self, create_flags: u32) -> io::Result<()> {
        let mut args = k::SetFlags { create_flags };
        self.ioctl_in(k::SET_FLAGS, &mut args).map(|_| ())
    }

    /// Raw ioctl against the kbase fd — escape hatch for the ioctls this
    /// crate does not wrap yet (keeps its arg struct repr(C)).
    pub fn ioctl_in<T>(&self, req: u32, arg: &mut T) -> io::Result<i32> {
        // musl's ioctl takes the request as c_int, glibc as c_ulong.
        #[cfg(target_env = "musl")]
        let req = req as libc::c_int;
        #[cfg(not(target_env = "musl"))]
        let req = req as libc::c_ulong;
        // SAFETY: each ioctl's arg struct is repr(C) with the kernel's layout.
        let r =
            unsafe { libc::ioctl(self.fd.as_raw_fd(), req, arg as *mut T as *mut libc::c_void) };
        if r < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(r)
        }
    }

    /// Negotiate the base UK version; returns the kernel's version.
    pub fn version_check(&self) -> io::Result<(u16, u16)> {
        let mut v = k::VersionCheck { major: BASE_UK_VERSION_MAJOR, minor: BASE_UK_VERSION_MINOR };
        self.ioctl_in(k::VERSION_CHECK, &mut v)?;
        Ok((v.major, v.minor))
    }

    /// Kernel driver version string, e.g. "K:r38p1(GPL)".
    pub fn ddk_version(&self) -> io::Result<String> {
        let mut buf = [0u8; 128];
        let mut args = k::GetDdkVersion {
            version_buffer: buf.as_mut_ptr() as u64,
            size: buf.len() as u32,
            padding: 0,
        };
        let n = self.ioctl_in(k::GET_DDK_VERSION, &mut args)?.min(buf.len() as i32) as usize;
        Ok(String::from_utf8_lossy(&buf[..n]).trim_end_matches('\0').to_string())
    }

    /// Query the GPU properties (product, revision, job slots, …).
    pub fn props(&self) -> io::Result<GpuProps> {
        let mut probe = k::GetGpuProps { buffer: 0, size: 0, flags: 0 };
        let needed = self.ioctl_in(k::GET_GPUPROPS, &mut probe)? as usize;
        let mut data = vec![0u8; needed];
        let mut args =
            k::GetGpuProps { buffer: data.as_mut_ptr() as u64, size: data.len() as u32, flags: 0 };
        let stored = self.ioctl_in(k::GET_GPUPROPS, &mut args)? as usize;
        GpuProps::parse(&data[..stored.min(needed)]).map_err(io::Error::other)
    }

    /// Allocate GPU memory: returns the kbase cookie/GPU VA and the kernel's
    /// out flags (SAME_VA, NEED_MMAP, CACHED_CPU…). CPU/GPU read/write and
    /// CACHED_CPU are always set because the CPU builds the command streams.
    pub fn mem_alloc(&self, bytes: usize, extra_flags: u64) -> io::Result<(u64, u64)> {
        let pages = page_count(bytes) as u64;
        let flags = extra_flags
            | crate::base::MemAllocFlags::PROT_CPU_RD
            | crate::base::MemAllocFlags::PROT_CPU_WR
            | crate::base::MemAllocFlags::PROT_GPU_RD
            | crate::base::MemAllocFlags::PROT_GPU_WR
            | crate::base::MemAllocFlags::CACHED_CPU;
        let mut u = k::MemAlloc {
            inp: k::MemAllocIn { va_pages: pages, commit_pages: pages, extension: 0, flags },
        };
        self.ioctl_in(k::MEM_ALLOC, &mut u)?;
        // SAFETY: reading the out variant after the kernel filled it.
        let out = unsafe { u.out };
        Ok((out.gpu_va, out.flags))
    }

    /// Map a region allocated by `mem_alloc` for the CPU; see `GpuMem::map`.
    pub fn mem_map(&self, gpu_va: u64, out_flags: u64, bytes: usize) -> io::Result<GpuMem> {
        let len = page_count(bytes) * PAGE_SIZE;
        GpuMem::map(self.fd.as_raw_fd(), gpu_va, out_flags, len)
    }

    /// Allocate GPU memory and map it for the CPU (and vice versa).
    /// `flags`: MEM_ALLOC_FLAG bits.
    pub fn alloc(&self, bytes: usize, extra_flags: u64) -> io::Result<GpuMem> {
        let (gpu_va, out_flags) = self.mem_alloc(bytes, extra_flags)?;
        self.mem_map(gpu_va, out_flags, bytes)
    }

    /// Free a region allocated by `mem_alloc` that was never mapped: the
    /// kernel consumes the pending cookie. Mapped SAME_VA regions (all
    /// allocations on 64-bit contexts of this driver) are freed by dropping
    /// the `GpuMem` mapping instead — the kernel refuses MEM_FREE on them.
    pub fn free(&self, mem: GpuMem) -> io::Result<()> {
        let gpu_va = mem.gpu_va;
        drop(mem); // unmap first
        let mut args = k::MemFree { gpu_addr: gpu_va };
        self.ioctl_in(k::MEM_FREE, &mut args).map(|_| ())
    }

    /// Cache maintenance for a CPU-written or CPU-read range of `mem`.
    pub fn sync(&self, mem: &GpuMem, op: u8) -> io::Result<()> {
        let mut args = k::MemSync {
            handle: mem.gpu_va,
            user_addr: mem.ptr.as_ptr() as u64,
            size: mem.len as u64,
            sync_type: op,
            padding: [0; 7],
        };
        self.ioctl_in(k::MEM_SYNC, &mut args).map(|_| ())
    }

    /// Submit a dependency graph of atoms. Atoms reference each other by
    /// `atom_number` through `pre_dep`.
    pub fn submit(&self, atoms: &[AtomV2]) -> io::Result<()> {
        let mut args = k::JobSubmit {
            addr: atoms.as_ptr() as u64,
            nr_atoms: atoms.len() as u32,
            stride: size_of::<AtomV2>() as u32,
        };
        self.ioctl_in(k::JOB_SUBMIT, &mut args).map(|_| ())
    }

    /// Set a software event so SOFT_EVENT_WAIT jobs continue.
    pub fn soft_event_set(&self, event_gpu_va: u64, status: u32) -> io::Result<()> {
        let mut args = k::SoftEventUpdate { event: event_gpu_va, new_status: status, flags: 0 };
        self.ioctl_in(k::SOFT_EVENT_UPDATE, &mut args).map(|_| ())
    }

    /// Wait for one completion event (poll + read of base_jd_event_v2).
    pub fn wait_event(&self, timeout: Option<Duration>) -> io::Result<Option<EventV2>> {
        let mut pfd = [libc::pollfd { fd: self.fd.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        let ms = timeout.map_or(-1, |t| t.as_millis().min(i32::MAX as u128) as i32);
        // SAFETY: pfd is a valid pollfd array of length 1.
        let r = unsafe { libc::poll(pfd.as_mut_ptr(), 1, ms) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        if r == 0 || pfd[0].revents & libc::POLLIN == 0 {
            return Ok(None);
        }
        let mut ev = EventV2::default();
        let mut off = 0;
        while off < size_of::<EventV2>() {
            // SAFETY: writing into the struct's own memory, offset by `off`.
            let n = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    (&mut ev as *mut EventV2 as *mut u8).add(off) as *mut libc::c_void,
                    size_of::<EventV2>() - off,
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            off += n as usize;
        }
        Ok(Some(ev))
    }
}

pub fn page_count(bytes: usize) -> usize {
    bytes.div_ceil(PAGE_SIZE)
}

/// A GPU-memory region backed by a CPU mapping. Dropping the struct unmaps
/// it, which frees the GPU side too (SAME_VA regions: "freed through
/// munmap").
pub struct GpuMem {
    pub(crate) gpu_va: u64,
    pub(crate) len: usize,
    ptr: NonNull<u8>,
    /// Flags returned by the kernel for this region.
    pub out_flags: u64,
    /// Whether this struct owns an mmap (SAME_VA regions are mapped already).
    mapped: bool,
}

impl GpuMem {
    fn map(fd: i32, gpu_va: u64, out_flags: u64, len: usize) -> io::Result<Self> {
        // The kbase cookie (a low VA near BASE_MEM_COOKIE_BASE) is the mmap
        // offset; the kernel maps the region at the address it hands back
        // (MAP_FIXED is refused by this driver) and puts the region there on
        // the GPU too: CPU VA == GPU VA.
        // SAFETY: standard mmap of the kbase cookie (offset = gpu_va).
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                gpu_va as libc::off_t,
            )
        };
        if p == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let ptr = NonNull::new(p as *mut u8).unwrap();
        Ok(Self { gpu_va: ptr.as_ptr() as u64, len, ptr, out_flags, mapped: true })
    }

    pub fn gpu_va(&self) -> u64 {
        self.gpu_va
    }

    pub fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for GpuMem {
    fn drop(&mut self) {
        if self.mapped {
            // SAFETY: the pointer came from mmap with the same length.
            unsafe { libc::munmap(self.ptr.as_ptr() as *mut libc::c_void, self.len) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_round_up() {
        assert_eq!(page_count(1), 1);
        assert_eq!(page_count(4096), 1);
        assert_eq!(page_count(4097), 2);
    }
}
