//! taunus-firstboot: one-time setup on the device, natively (the image was built on x86_64 without
//! running any package scripts). Run by /init while /etc/.firstboot exists; the boot screen's bar
//! follows /run/taunus-progress.
use taunus_system::{log, run};

#[path = "taunus-firstboot/accounts.rs"]
mod accounts;
#[path = "taunus-firstboot/packages.rs"]
mod packages;
#[path = "taunus-firstboot/services.rs"]
mod services;

const TAG: &str = "taunus-firstboot";

/// The boot screen's percentage.
fn prog(p: u32) {
    let _ = std::fs::write(taunus_system::PROGRESS_FILE, format!("{p}\n"));
}

/// Grow the root filesystem to fill the system partition.
fn grow_root(p: &taunus_device::Profile) {
    match taunus_system::block::partition(&p.storage, &p.storage.system) {
        Some(root)
            if taunus_system::block::ext4_label(&root).as_deref()
                == Some(p.storage.root_label.as_str()) =>
        {
            run(&["resize2fs", &root.to_string_lossy()]);
        }
        _ => log(
            TAG,
            &format!(
                "no {} filesystem on the {} partition, not resizing",
                p.storage.root_label, p.storage.system
            ),
        ),
    }
}

fn main() {
    std::env::set_var("PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
    let p = taunus_system::profile(TAG);
    prog(2);

    // 1. package install scripts and owners
    packages::set_up();
    prog(92);
    run(&["udevadm", "hwdb", "--update"]);

    // 2. the root filesystem's size
    grow_root(p);

    prog(95);
    // 3. users
    let user = taunus_system::SESSION_USER;
    let home = format!("/home/{user}");
    accounts::set_up(user, &home);

    prog(98);
    // 4. services
    services::enable();
    services::authorize_debug_keys(user, &home);
    services::step_clock_on_start();

    // the update that brought this image (cargo xtask deploy) is not needed any more
    let _ = std::fs::remove_dir_all("/data/update");
    run(&["setup-timezone", "-z", "Europe/Berlin"]);
    unsafe { libc::sync() };
    prog(100);
}
