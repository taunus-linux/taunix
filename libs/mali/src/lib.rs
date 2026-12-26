//! Userspace driver for the Mali GPU behind the kernel's kbase interface
//! (`/dev/mali0`), as used on devices without DRM where kbase is the only GPU
//! entry point (tabs6lite: Mali-G72, Samsung Bifrost r38p1, JM backend, base
//! 11.35 on the 4.14 kernel).
//!
//! This crate covers the foundation:
//! - ioctl bindings translated from the r38p1 UAPI headers
//!   (`include/uapi/gpu/arm/bv_r38p1/` of the kernel tree in use)
//! - version handshake and GPU property query
//! - CPU/GPU-shared memory (alloc, mmap, sync, free)
//! - job (atom) submission and completion events
//!
//! On top of this, render jobs (tiler/fragment/compute command streams) follow
//! the model of Mesa's panfrost work; shader translation is separate.
//!
//! The device must be openable by the session user: on the tabs6lite image the
//! udev rule ships `/dev/mali0` with the `render` group (device profile owns
//! device specifics, not this crate).

mod base;
mod device;
pub mod ioctl;
pub mod job;
mod mem;
mod props;

pub use base::{
    AtomV2, CoreReq, Dep, Dependency, EventCode, EventV2, MemAllocFlags, Prio, SyncSetOp,
};
pub use device::Device;
pub use mem::GpuMem;
pub use props::GpuProps;
