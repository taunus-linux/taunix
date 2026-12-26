//! kbase UAPI: ioctl numbers and argument structs, translated from
//! `include/uapi/gpu/arm/bv_r38p1/mali_kbase_ioctl.h` and
//! `jm/mali_kbase_jm_ioctl.h` (base 11.35, GPL-2.0-with-syscall-note).

use std::mem::size_of;

// asm-generic/ioctl.h encoding
const NR_BITS: u32 = 8;
const TYPE_BITS: u32 = 8;
const SIZE_BITS: u32 = 14;
const NR_SHIFT: u32 = 0;
const TYPE_SHIFT: u32 = NR_BITS;
const SIZE_SHIFT: u32 = TYPE_SHIFT + TYPE_BITS;
const DIR_SHIFT: u32 = SIZE_SHIFT + SIZE_BITS;
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

const fn ioc(dir: u32, ty: u32, nr: u32, size: usize) -> u32 {
    (dir << DIR_SHIFT)
        | (ty << TYPE_SHIFT)
        | (nr << NR_SHIFT)
        | (((size as u32) & ((1 << SIZE_BITS) - 1)) << SIZE_SHIFT)
}
// Direction helpers kept for the ioctls added later (fences, disjoint query…).
#[allow(dead_code)]
const fn io(ty: u32, nr: u32) -> u32 {
    ioc(0, ty, nr, 0)
}
#[allow(dead_code)]
const fn iow<T>(ty: u32, nr: u32) -> u32 {
    ioc(IOC_WRITE, ty, nr, size_of::<T>())
}
#[allow(dead_code)]
const fn ior<T>(ty: u32, nr: u32) -> u32 {
    ioc(IOC_READ, ty, nr, size_of::<T>())
}
const fn iowr<T>(ty: u32, nr: u32) -> u32 {
    ioc(IOC_WRITE | IOC_READ, ty, nr, size_of::<T>())
}

pub const KBASE_IOCTL_TYPE: u32 = 0x80;

/// KBASE_IOCTL_VERSION_CHECK (jm/mali_kbase_jm_ioctl.h)
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct VersionCheck {
    pub major: u16,
    pub minor: u16,
}
pub const VERSION_CHECK: u32 = iowr::<VersionCheck>(KBASE_IOCTL_TYPE, 0);

/// KBASE_IOCTL_SET_FLAGS: kernel context creation flags (base_context_create_flags).
pub const SET_FLAGS: u32 = iow::<SetFlags>(KBASE_IOCTL_TYPE, 1);
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct SetFlags {
    pub create_flags: u32,
}

/// KBASE_IOCTL_GET_GPUPROPS: size 0 first to get the needed buffer size.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct GetGpuProps {
    pub buffer: u64,
    pub size: u32,
    pub flags: u32,
}
pub const GET_GPUPROPS: u32 = iow::<GetGpuProps>(KBASE_IOCTL_TYPE, 3);

/// KBASE_IOCTL_JOB_SUBMIT: the kernel reads `nr_atoms` atoms from `addr`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct JobSubmit {
    pub addr: u64,
    pub nr_atoms: u32,
    pub stride: u32,
}
pub const JOB_SUBMIT: u32 = iow::<JobSubmit>(KBASE_IOCTL_TYPE, 2);

/// KBASE_IOCTL_MEM_ALLOC (union kbase_ioctl_mem_alloc).
#[repr(C)]
#[derive(Clone, Copy)]
pub union MemAlloc {
    pub inp: MemAllocIn,
    pub out: MemAllocOut,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MemAllocIn {
    pub va_pages: u64,
    pub commit_pages: u64,
    pub extension: u64,
    pub flags: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MemAllocOut {
    pub flags: u64,
    pub gpu_va: u64,
}
pub const MEM_ALLOC: u32 = iowr::<MemAlloc>(KBASE_IOCTL_TYPE, 5);

/// KBASE_IOCTL_MEM_QUERY (union, in.query out.value).
#[repr(C)]
#[derive(Clone, Copy)]
pub union MemQuery {
    pub inp: MemQueryIn,
    pub out: MemQueryOut,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MemQueryIn {
    pub gpu_addr: u64,
    pub query: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MemQueryOut {
    pub value: u64,
}
pub const MEM_QUERY: u32 = iowr::<MemQuery>(KBASE_IOCTL_TYPE, 6);
pub const MEM_QUERY_COMMIT_SIZE: u64 = 1;
pub const MEM_QUERY_VA_SIZE: u64 = 2;
pub const MEM_QUERY_FLAGS: u64 = 3;

/// KBASE_IOCTL_MEM_FREE.
pub const MEM_FREE: u32 = iow::<MemFree>(KBASE_IOCTL_TYPE, 7);
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MemFree {
    pub gpu_addr: u64,
}

/// KBASE_IOCTL_GET_DDK_VERSION: kernel writes a NUL-terminated string into
/// `version_buffer`; returns the number of bytes written (including the NUL).
pub const GET_DDK_VERSION: u32 = iow::<GetDdkVersion>(KBASE_IOCTL_TYPE, 13);
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct GetDdkVersion {
    pub version_buffer: u64,
    pub size: u32,
    pub padding: u32,
}

/// KBASE_IOCTL_MEM_COMMIT.
pub const MEM_COMMIT: u32 = iow::<MemCommit>(KBASE_IOCTL_TYPE, 20);
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MemCommit {
    pub gpu_addr: u64,
    pub pages: u64,
}

/// KBASE_IOCTL_MEM_SYNC: cache maintenance; `type` is a SYNCSET_OP value.
pub const MEM_SYNC: u32 = iow::<MemSync>(KBASE_IOCTL_TYPE, 15);
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MemSync {
    pub handle: u64,
    pub user_addr: u64,
    pub size: u64,
    pub sync_type: u8,
    pub padding: [u8; 7],
}

/// KBASE_IOCTL_SOFT_EVENT_UPDATE.
pub const SOFT_EVENT_UPDATE: u32 = iow::<SoftEventUpdate>(KBASE_IOCTL_TYPE, 28);
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct SoftEventUpdate {
    pub event: u64,
    pub new_status: u32,
    pub flags: u32,
}

/// KBASE_IOCTL_GET_CPU_GPU_TIMEINFO (union kbase_ioctl_get_cpu_gpu_timeinfo).
#[repr(C)]
#[derive(Clone, Copy)]
pub union CpuGpuTimeInfo {
    pub inp: CpuGpuTimeInfoIn,
    pub out: CpuGpuTimeInfoOut,
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CpuGpuTimeInfoIn {
    pub request_flags: u32,
    pub paddings: [u32; 7],
}
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CpuGpuTimeInfoOut {
    pub sec: u64,
    pub nsec: u32,
    pub padding: u32,
    pub timestamp: u64,
    pub cycle_counter: u64,
}
pub const GET_CPU_GPU_TIMEINFO: u32 = iowr::<CpuGpuTimeInfo>(KBASE_IOCTL_TYPE, 50);

// GPU property keys (GET_GPUPROPS buffer format: u32 key, low 2 bits give the
// value size 0=u8 1=u16 2=u32 3=u64, value directly after the key).
pub const GPUPROP_PRODUCT_ID: u32 = 1;
pub const GPUPROP_MINOR_REVISION: u32 = 3;
pub const GPUPROP_MAJOR_REVISION: u32 = 4;
pub const GPUPROP_GPU_FREQ_KHZ_MAX: u32 = 6;
pub const GPUPROP_RAW_JS_PRESENT: u32 = 34;
pub const GPUPROP_RAW_GPU_ID: u32 = 55;
pub const GPUPROP_NUM_EXEC_ENGINES: u32 = 82;
pub const GPUPROP_VALUE_SIZE_U8: u32 = 0x0;
pub const GPUPROP_VALUE_SIZE_U16: u32 = 0x1;
pub const GPUPROP_VALUE_SIZE_U32: u32 = 0x2;
pub const GPUPROP_VALUE_SIZE_U64: u32 = 0x3;

#[cfg(test)]
mod tests {
    use super::*;

    const fn expected(dir: u32, ty: u32, nr: u32, size: usize) -> u32 {
        (dir << 30) | ((size as u32) << 16) | (ty << 8) | nr
    }

    #[test]
    fn ioctl_numbers_match_the_kernel_macros() {
        // Hand-computed from _IOWR/_IOW/_IOR(_IO...) semantics.
        assert_eq!(VERSION_CHECK, expected(3, 0x80, 0, 4));
        assert_eq!(JOB_SUBMIT, expected(1, 0x80, 2, 16));
        assert_eq!(MEM_ALLOC, expected(3, 0x80, 5, 32));
        assert_eq!(MEM_FREE, expected(1, 0x80, 7, 8));
        assert_eq!(GET_DDK_VERSION, expected(1, 0x80, 13, 16));
        assert_eq!(GET_CPU_GPU_TIMEINFO, expected(3, 0x80, 50, 32));
    }

    #[test]
    fn arg_sizes_match_the_c_layouts() {
        assert_eq!(size_of::<VersionCheck>(), 4);
        assert_eq!(size_of::<JobSubmit>(), 16);
        assert_eq!(size_of::<MemAlloc>(), 32);
        assert_eq!(size_of::<MemQuery>(), 16);
        assert_eq!(size_of::<MemSync>(), 32);
        assert_eq!(size_of::<CpuGpuTimeInfo>(), 32);
        assert_eq!(size_of::<GetGpuProps>(), 16);
    }
}
