//! Taunus: build, check, and install. The image is for one device (DEVICE in build.conf, default
//! athena: Echo Show 8 2nd gen); its facts are in devices/<DEVICE>/device.toml, the programs are
//! the same for every device. Run from the repository root: `cargo xtask <command>`.
mod check;
mod config;
mod device;
mod flash;
mod image;
mod ldac;
mod ldrop;
mod programs;
mod progress;
mod run;
mod runtimes;
mod sdcard;
mod sdk;
mod send;
mod skills;
mod stamp;
mod sync;
mod tests_run;

use config::Config;
use run::{say, Result};

const HELP: &str = "\
cargo xtask <command> [--force]

  kernel          build the mainline kernel -> out/boot.img (athena; speaker tuning filled in)
  rootfs [--no-test]
                  build the root filesystem image -> out/rootfs.img (debug builds:
                  out/rootfs-debug.img); --no-test: not the unit tests first (CI runs them in
                  its own job)
  sdcard [--no-test]
                  the SD card image of a Raspberry Pi device (rpi4, rpi4-touch): partition
                  table, boot partition, root filesystem, user partition
                  -> out/sdcard-<device>.img(.gz); builds the rootfs first
  all             kernel (only if missing or its inputs are newer) + rootfs
  check           sanity-check the built image without booting it
  tdt             build tdt (PC tool, symlinked into ~/.local/bin) and tdtd (device daemon)
  sdk             generate the C# and Ruby bindings (sdk/) from the api.toml files; also run by
                  test and rootfs
  ui              build the Rust programs (apps, session, system -> work/stage)
  test [--all]    unit tests of the crates that changed (or depend on a changed one) since they
                  last passed; also run by rootfs
  sync            apply image/ + programs to the RUNNING device, no reboot, restart changed
                  programs; built fast (cargo profile \"sync\": little optimisation), without
                  the tests
  deploy [--boot] [--wipe-data]
                  install the built image (--boot: and out/boot.img) on the running device over
                  USB, reboot, wait for first-boot setup; --wipe-data also erases the user
                  partition and does not wait
  flash           install out/boot.img + the built image from TWRP (fallback)
  flash --restore <backup dir>
                  stock boot + system + vendor back, from TWRP
  status          build running on the device vs the last local build
  skill-key       make the skill signing key (once, ~/.config/taunus) and put its public half
                  into image/rootfs

Unchanged steps are skipped; --force runs them all (rootfs: also to pick up newer Alpine
packages).
All device access goes through tdt (flash: adb in TWRP). sync and deploy need rooted debugging
on the device.
Build settings: build.conf (see build.conf.example).";

/// What was asked for.
pub struct Args {
    pub command: String,
    pub force: bool,
    pub boot: bool,
    pub no_test: bool,
    pub wipe_data: bool,
    pub restore: Option<String>,
}

fn parse(args: &[String]) -> Result<Args> {
    let mut a = Args {
        command: String::new(),
        force: false,
        boot: false,
        no_test: false,
        wipe_data: false,
        restore: None,
    };
    let mut it = args.iter();
    a.command = it.next().cloned().unwrap_or_default();
    while let Some(x) = it.next() {
        match (a.command.as_str(), x.as_str()) {
            (_, "--force") | ("test", "--all") => a.force = true,
            ("deploy", "--boot") => a.boot = true,
            ("rootfs" | "all" | "sdcard", "--no-test") => a.no_test = true,
            ("deploy", "--wipe-data") => a.wipe_data = true,
            ("flash", "--restore") => {
                a.restore = Some(it.next().ok_or("--restore needs the backup dir")?.clone())
            }
            (c, x) => return Err(format!("unknown {c} option {x}")),
        }
    }
    Ok(a)
}

fn execute(a: &Args) -> Result<()> {
    let known = [
        "kernel",
        "rootfs",
        "all",
        "check",
        "tdt",
        "ui",
        "sdk",
        "sdcard",
        "test",
        "sync",
        "deploy",
        "flash",
        "status",
        "skill-key",
    ];
    if !known.contains(&a.command.as_str()) {
        eprintln!("{HELP}");
        std::process::exit(2);
    }
    if let Some(dir) = &a.restore {
        return flash::restore(std::path::Path::new(dir));
    }
    let c = Config::load()?;
    if a.command == "status" {
        return device::status(&c);
    }
    // two builds at once write the same files
    let _lock = run::lock(&c.base.join("xtask.lock"))?;
    match a.command.as_str() {
        "kernel" => image::kernel(&c),
        "rootfs" => image::rootfs(&c, a.force, a.no_test),
        "all" => {
            if !image::has_kernel(&c) {
                say(&format!("{}: no kernel of its own (the image brings it)", c.device));
            } else if image::kernel_stale(&c) || a.force {
                image::kernel(&c)?;
            } else {
                say("kernel up to date (out/boot.img)");
            }
            image::rootfs(&c, a.force, a.no_test)
        }
        "sdcard" => sdcard::build(&c, a.force, a.no_test),
        "check" => check::image(&c),
        "tdt" => programs::tdt(&c),
        "ui" => programs::ui(&c, "release"),
        "sdk" => sdk::generate(&c, a.force),
        "skill-key" => skills::key(&c),
        "test" => tests_run::all(&c, a.force),
        "sync" => sync::live(&c, a.force),
        "deploy" | "flash"
            if c.device_dirs().iter().any(|d| d.join("boot/config.txt").is_file()) =>
        {
            Err(format!(
                "{} boots from an SD card: write a new one (cargo xtask sdcard), there is no \
                 deploy or flash",
                c.device
            ))
        }
        "deploy" => device::deploy(&c, a.boot, a.wipe_data),
        "flash" => flash::images(&c),
        _ => unreachable!(),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = parse(&args).and_then(|a| execute(&a)) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
