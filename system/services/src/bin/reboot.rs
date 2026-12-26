//! reboot [recovery]: root runs /sbin/reboot (or LINUX_REBOOT_CMD_RESTART2 for recovery), the
//! session user asks taunus-hwd.
fn main() {
    let req = match std::env::args().nth(1).as_deref() {
        Some("recovery" | "--recovery") => taunus_system::hwd::Request::RebootRecovery,
        _ => taunus_system::hwd::Request::Reboot,
    };
    taunus_system::power::main(req)
}
