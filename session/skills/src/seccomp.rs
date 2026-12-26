//! The system calls a skill may not make, whatever it is (docs/SKILLS.md). Two filters: new
//! processes are refused (threads are fine: Ruby needs them), and the kernel's tools for escaping
//! or watching others.
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen as Len, SeccompCmpOp as Op,
    SeccompCondition as Cond, SeccompFilter, SeccompRule, TargetArch,
};
use std::collections::BTreeMap;

#[cfg(target_arch = "aarch64")]
const ARCH: TargetArch = TargetArch::aarch64;
#[cfg(target_arch = "x86_64")]
const ARCH: TargetArch = TargetArch::x86_64;

/// Refused outright (EPERM).
fn denied() -> Vec<libc::c_long> {
    #[allow(unused_mut)]
    let mut v = vec![
        libc::SYS_ptrace,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_pivot_root,
        libc::SYS_chroot,
        libc::SYS_unshare,
        libc::SYS_setns,
        libc::SYS_bpf,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        libc::SYS_kexec_load,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
        libc::SYS_swapon,
        libc::SYS_swapoff,
        libc::SYS_reboot,
        libc::SYS_acct,
        libc::SYS_quotactl,
        libc::SYS_syslog,
        libc::SYS_mknodat,
        libc::SYS_name_to_handle_at,
        libc::SYS_open_by_handle_at,
        libc::SYS_fanotify_init,
        libc::SYS_kcmp,
        libc::SYS_open_tree,
        libc::SYS_move_mount,
        libc::SYS_fsopen,
        libc::SYS_fsmount,
        libc::SYS_fsconfig,
        libc::SYS_fspick,
        libc::SYS_mount_setattr,
        libc::SYS_pidfd_getfd,
        libc::SYS_execveat,
    ];
    #[cfg(target_arch = "x86_64")]
    v.extend([libc::SYS_mknod, libc::SYS_fork, libc::SYS_vfork]);
    v
}

fn program(
    rules: BTreeMap<i64, Vec<SeccompRule>>,
    action: SeccompAction,
) -> Result<BpfProgram, String> {
    SeccompFilter::new(rules, SeccompAction::Allow, action, ARCH)
        .and_then(|f| f.try_into())
        .map_err(|e| format!("seccomp: {e}"))
}

pub fn apply() -> Result<(), String> {
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        denied().into_iter().map(|s| (s, vec![])).collect();
    // only Unix sockets (there is no network in the sandbox anyway, and no socket file to reach)
    let not_unix =
        Cond::new(0, Len::Dword, Op::Ne, libc::AF_UNIX as u64).map_err(|e| e.to_string())?;
    rules.insert(
        libc::SYS_socket,
        vec![SeccompRule::new(vec![not_unix]).map_err(|e| e.to_string())?],
    );
    // clone without CLONE_THREAD is a new process
    let process = Cond::new(0, Len::Qword, Op::MaskedEq(libc::CLONE_THREAD as u64), 0)
        .map_err(|e| e.to_string())?;
    rules
        .insert(libc::SYS_clone, vec![SeccompRule::new(vec![process]).map_err(|e| e.to_string())?]);
    let deny = program(rules, SeccompAction::Errno(libc::EPERM as u32))?;
    // clone3 hides its flags in memory: "not there", so the C library falls back to clone (checked
    // above)
    let clone3 = program(
        [(libc::SYS_clone3, vec![])].into_iter().collect(),
        SeccompAction::Errno(libc::ENOSYS as u32),
    )?;
    seccompiler::apply_filter(&clone3).map_err(|e| format!("seccomp: {e}"))?;
    seccompiler::apply_filter(&deny).map_err(|e| format!("seccomp: {e}"))
}
