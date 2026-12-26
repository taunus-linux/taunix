//! GPU/CPU shared memory: the CPU mapping of a kbase region.

use std::io;
use std::ptr::NonNull;

const PAGE_SIZE: usize = 4096;

/// The mmap length of a region holding `bytes`.
pub(crate) fn mapped_len(bytes: usize) -> usize {
    page_count(bytes) * PAGE_SIZE
}

pub(crate) fn page_count(bytes: usize) -> usize {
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
}

impl GpuMem {
    pub(crate) fn map(fd: i32, gpu_va: u64, out_flags: u64, len: usize) -> io::Result<Self> {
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
        Ok(Self { gpu_va: ptr.as_ptr() as u64, len, ptr, out_flags })
    }

    pub fn gpu_va(&self) -> u64 {
        self.gpu_va
    }

    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: the mapping is `len` readable bytes for as long as `self` lives.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `as_bytes`, and `&mut self` makes the slice unique on the CPU side.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for GpuMem {
    fn drop(&mut self) {
        // SAFETY: the pointer came from mmap with the same length.
        unsafe { libc::munmap(self.ptr.as_ptr() as *mut libc::c_void, self.len) };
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
