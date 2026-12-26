//! mali-probe: query the kbase GPU interface and test GPU/CPU shared memory.
//! Built static so it can run from recovery too. Run: mali-probe [/dev/mali0]

use std::io::{self, Write};
use std::time::Duration;
use taunus_mali::{job, AtomV2, CoreReq, Device, EventCode, MemAllocFlags, SyncSetOp};

/// Test pattern written by the CPU ("GPU_OK!").
const CPU_MAGIC: u64 = 0x4750_555F_4F4B_2100;

fn main() {
    if let Err(e) = run() {
        eprintln!("mali-probe: {e}");
        std::process::exit(1);
    }
}

fn say(msg: &str) {
    // stderr: unbuffered, survives process::exit and adb's pipes.
    let mut err = io::stderr().lock();
    let _ = writeln!(err, "{msg}");
}

fn run() -> io::Result<()> {
    let path = std::env::args().nth(1).unwrap_or_else(|| "/dev/mali0".into());
    let dev = Device::open_at(&path)?;
    say("open: context created (version check + set flags)");
    print_gpu_info(&dev)?;
    memory_round_trip(&dev)?;
    write_value_job(&dev)?;
    say("ok");
    Ok(())
}

fn print_gpu_info(dev: &Device) -> io::Result<()> {
    let (major, minor) = dev.base_version();
    say(&format!("kbase base version: {major}.{minor} (userspace wants 11.35)"));
    say(&format!("kernel driver: {}", dev.ddk_version()?));
    let props = dev.props()?;
    say(&format!(
        "gpu: {} (product {:#x}, {}), exec engines {}, js present {:#x}",
        props.product_name(),
        props.product_id().unwrap_or(0),
        props.revision().unwrap_or_else(|| "?".into()),
        props.num_exec_engines().map(|n| n.to_string()).unwrap_or_else(|| "?".into()),
        props.js_present().unwrap_or(0)
    ));
    if let Some(khz) = props.max_frequency_khz() {
        say(&format!("max frequency: {} MHz", khz / 1000));
    }
    Ok(())
}

/// Shared memory round trip through the GPU MMU allocation path.
fn memory_round_trip(dev: &Device) -> io::Result<()> {
    let (gpu_va, out_flags) = dev.mem_alloc(64 * 1024, 0)?;
    say(&format!(
        "mem_alloc: cookie/gpu_va {:#x}, out flags {:#x}{}",
        gpu_va,
        out_flags,
        if out_flags & MemAllocFlags::NEED_MMAP != 0 { " (needs mmap)" } else { " (same va)" }
    ));
    let mut mem = dev.mem_map(gpu_va, out_flags, 64 * 1024)?;
    say(&format!(
        "mem_map: mapped at {:#x} (gpu va {:#x})",
        mem.as_bytes().as_ptr() as u64,
        mem.gpu_va()
    ));
    mem.as_bytes_mut()[..8].copy_from_slice(&CPU_MAGIC.to_le_bytes());
    dev.sync(&mem, SyncSetOp::MSYNC)?; // clean CPU -> memory
    dev.sync(&mem, SyncSetOp::CSYNC)?; // invalidate memory -> CPU
    assert_eq!(&mem.as_bytes()[..8], &CPU_MAGIC.to_le_bytes(), "readback");
    drop(mem); // munmap frees the GPU side (SAME_VA is "freed through munmap")
    say("mem: 64 KiB alloc/map/sync/drop ok");
    Ok(())
}

/// The GPU runs one write-value job: proves job chains, atoms and events.
fn write_value_job(dev: &Device) -> io::Result<()> {
    const MAGIC: u64 = 0x4750_555f_4a4f_4221; // "!BOJ_UPG"
    let flags = MemAllocFlags::PROT_GPU_RD | MemAllocFlags::PROT_GPU_WR;
    let mut mem = dev.alloc(4096, flags)?;
    let target = mem.gpu_va() + 256;
    let job = job::write_value(1, target, job::WriteValueType::Immediate64, MAGIC);
    mem.as_bytes_mut().fill(0);
    mem.as_bytes_mut()[..job.len()].copy_from_slice(&job);
    dev.sync(&mem, SyncSetOp::MSYNC)?;
    dev.submit(&[AtomV2::new(1, CoreReq::CS, mem.gpu_va())])?;
    let ev = dev.wait_event(Some(Duration::from_secs(5)))?.ok_or_else(|| {
        io::Error::new(io::ErrorKind::TimedOut, "write-value job: no event in 5 s")
    })?;
    dev.sync(&mem, SyncSetOp::CSYNC)?;
    let got = u64::from_le_bytes(mem.as_bytes()[256..264].try_into().unwrap());
    let status = job::JobHeader::exception_status(mem.as_bytes());
    say(&format!(
        "write-value job: event {:?} (atom {}), header status {status:#x}, value {got:#x}",
        EventCode::from_u32(ev.event_code),
        ev.atom_number
    ));
    if got != MAGIC {
        return Err(io::Error::other("write-value job: the GPU did not write the value"));
    }
    say("job: GPU wrote the value");
    Ok(())
}
