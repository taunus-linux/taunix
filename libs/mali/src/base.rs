//! kbase UAPI base types: memory flags, job requirements, atoms and events.
//! Translated from `mali_base_common_kernel.h` and `jm/mali_base_jm_kernel.h`.

/// base_mem_alloc_flags (IN parts) for KBASE_IOCTL_MEM_ALLOC.
pub struct MemAllocFlags;
impl MemAllocFlags {
    pub const PROT_CPU_RD: u64 = 1 << 0;
    pub const PROT_CPU_WR: u64 = 1 << 1;
    pub const PROT_GPU_RD: u64 = 1 << 2;
    pub const PROT_GPU_WR: u64 = 1 << 3;
    pub const PROT_GPU_EX: u64 = 1 << 4;
    /// Grow backing store on GPU page fault.
    pub const GROW_ON_GPF: u64 = 1 << 9;
    pub const COHERENT_SYSTEM: u64 = 1 << 10;
    pub const COHERENT_LOCAL: u64 = 1 << 11;
    /// Should be cached on the CPU (OUT: returned if actually cached).
    pub const CACHED_CPU: u64 = 1 << 12;
    /// Must have the same VA on GPU and CPU.
    pub const SAME_VA: u64 = 1 << 13;
    /// OUT: mmap is needed to acquire the CPU mapping.
    pub const NEED_MMAP: u64 = 1 << 14;
    pub const COHERENT_SYSTEM_REQUIRED: u64 = 1 << 15;
    pub const DONT_NEED: u64 = 1 << 17;
    pub const IMPORT_SHARED: u64 = 1 << 18;
    /// AARCH64 MMU mode only.
    pub const UNCACHED_GPU: u64 = 1 << 21;
    /// jm/mali_base_jm_kernel.h: grow-allocations align after the initial commit.
    pub const TILER_ALIGN_TOP: u64 = 1 << 20;
}

/// basep_syncset types for KBASE_IOCTL_MEM_SYNC (mali_base_mem_priv.h).
pub struct SyncSetOp;
impl SyncSetOp {
    /// CPU -> memory (clean).
    pub const MSYNC: u8 = 1 << 0;
    /// Memory -> CPU (invalidate).
    pub const CSYNC: u8 = 1 << 1;
}

/// base_jd_core_req bits: what a job (atom) needs from the GPU.
pub struct CoreReq;
impl CoreReq {
    /// Dependency only, runs nothing.
    pub const DEP: u32 = 0;
    pub const FS: u32 = 1 << 0;
    pub const CS: u32 = 1 << 1;
    pub const T: u32 = 1 << 2;
    pub const CF: u32 = 1 << 3;
    pub const V: u32 = 1 << 4;
    pub const EVENT_COALESCE: u32 = 1 << 5;
    pub const COHERENT_GROUP: u32 = 1 << 6;
    pub const PERMON: u32 = 1 << 7;
    pub const EXTERNAL_RESOURCES: u32 = 1 << 8;
    /// SW-defined job: handled by the driver, not the GPU.
    pub const SOFT_JOB: u32 = 1 << 9;
    pub const ONLY_COMPUTE: u32 = 1 << 10;
    pub const SPECIFIC_COHERENT_GROUP: u32 = 1 << 11;
    pub const EVENT_ONLY_ON_FAILURE: u32 = 1 << 12;
    pub const FS_AFBC: u32 = 1 << 13;
    pub const SKIP_CACHE_START: u32 = 1 << 15;
    pub const SKIP_CACHE_END: u32 = 1 << 16;
    pub const JOB_SLOT: u32 = 1 << 17;
    pub const START_RENDERPASS: u32 = 1 << 18;
    pub const END_RENDERPASS: u32 = 1 << 19;
    // SOFT_JOB | sub-type:
    pub const SOFT_DUMP_CPU_GPU_TIME: u32 = Self::SOFT_JOB | 0x1;
    pub const SOFT_EVENT_WAIT: u32 = Self::SOFT_JOB | 0x5;
    pub const SOFT_EVENT_SET: u32 = Self::SOFT_JOB | 0x6;
    pub const SOFT_EVENT_RESET: u32 = Self::SOFT_JOB | 0x7;
}

/// base_jd_dep_type.
pub struct Dep;
impl Dep {
    pub const INVALID: u8 = 0;
    pub const DATA: u8 = 1 << 0;
    /// Ordering only: errors are not propagated.
    pub const ORDER: u8 = 1 << 1;
}

/// base_jd_prio.
pub struct Prio;
impl Prio {
    pub const MEDIUM: u8 = 0;
    pub const HIGH: u8 = 1;
    pub const LOW: u8 = 2;
    pub const REALTIME: u8 = 3;
}

/// base_jd_event_code values relevant to userspace (full ranges in the header).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventCode {
    Done,
    Terminated,
    /// Any fault/exception code in the HW fault or SW error range.
    Fault(u32),
    /// Software events we do not interpret further (cancelled, invalid, …).
    Sw(u32),
    Unknown(u32),
}

impl EventCode {
    pub fn from_u32(code: u32) -> Self {
        const SW_EVENT: u32 = 1 << 14;
        const SW_SUCCESS: u32 = 1 << 13;
        const HW_NONFAULT_END: u32 = 0x40;
        const FAULT_OR_SW_ERROR_END: u32 = SW_EVENT | (3 << 11) | 0x3FF;
        match code {
            0x01 => Self::Done,
            0x04 => Self::Terminated,
            c if c < HW_NONFAULT_END => Self::Unknown(c),
            c if c < FAULT_OR_SW_ERROR_END => {
                if c & SW_EVENT != 0 && c & SW_SUCCESS != 0 {
                    Self::Sw(c)
                } else {
                    Self::Fault(c)
                }
            }
            c => Self::Sw(c),
        }
    }

    pub fn is_success(self) -> bool {
        matches!(self, Self::Done)
    }
}

/// struct base_dependency.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Dependency {
    pub atom_id: u8,
    pub dependency_type: u8,
}

/// struct base_jd_atom_v2: node of the dependency graph the kernel runs.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AtomV2 {
    /// GPU address of a job chain (base_jd_fragment CPU address for END_RENDERPASS).
    pub jc: u64,
    /// Untouched by the driver.
    pub udata: [u64; 2],
    pub extres_list: u64,
    pub nr_extres: u16,
    /// Zero-terminated JIT ids; must be zero (11.20+).
    pub jit_id: [u8; 2],
    pub pre_dep: [Dependency; 2],
    pub atom_number: u8,
    pub prio: u8,
    pub device_nr: u8,
    pub jobslot: u8,
    pub core_req: u32,
    pub renderpass_id: u8,
    pub padding: [u8; 7],
}

impl Default for AtomV2 {
    fn default() -> Self {
        Self {
            jc: 0,
            udata: [0; 2],
            extres_list: 0,
            nr_extres: 0,
            jit_id: [0; 2],
            pre_dep: [Dependency::default(); 2],
            atom_number: 0,
            prio: Prio::MEDIUM,
            device_nr: 0,
            jobslot: 0,
            core_req: CoreReq::DEP,
            renderpass_id: 0,
            padding: [0; 7],
        }
    }
}

impl AtomV2 {
    pub fn new(atom_number: u8, core_req: u32, jc: u64) -> Self {
        Self { atom_number, core_req, jc, ..Self::default() }
    }
}

/// struct base_jd_event_v2, read() from the kbase fd on completion.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct EventV2 {
    pub event_code: u32,
    pub atom_number: u8,
    pub padding: [u8; 3],
    pub udata: [u64; 2],
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn layouts_match_the_c_headers() {
        // base_dependency 2 bytes × 2, udata 16, three u64 pointers, 4 u8s,
        // u32 core_req, u8 + 7 padding = 56.
        assert_eq!(size_of::<Dependency>(), 2);
        assert_eq!(size_of::<AtomV2>(), 56);
        assert_eq!(size_of::<EventV2>(), 24);
    }

    #[test]
    fn event_codes_classify() {
        assert_eq!(EventCode::from_u32(0x01), EventCode::Done);
        assert!(EventCode::from_u32(0x01).is_success());
        assert_eq!(EventCode::from_u32(0xC1), EventCode::Fault(0xC1));
        assert_eq!(EventCode::from_u32(0x04), EventCode::Terminated);
        assert!(!EventCode::from_u32(0x04).is_success());
        // BASE_JD_EVENT_JOB_CANCELLED: SW event, job type, no success bit.
        assert_eq!(EventCode::from_u32(0x4002), EventCode::Fault(0x4002));
        // BASE_JD_EVENT_DRV_TERMINATED: SW success/info.
        assert_eq!(EventCode::from_u32(0x7000), EventCode::Sw(0x7000));
    }
}
