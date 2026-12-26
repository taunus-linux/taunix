//! taunus-usb [start|stop]: the USB device-mode gadget (configfs): CDC ACM (serial console,
//! /dev/ttyGS0) + CDC NCM (network, 172.16.42.1/24; the host gets .2-.9 from udhcpd). Strings and
//! serial number from the device profile. Run by /init before OpenRC.
use std::fs;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::time::Duration;
use taunus_system::{log, log_failure};

const TAG: &str = "taunus-usb";
const G: &str = "/sys/kernel/config/usb_gadget/taunus";
const ADDR: [u8; 4] = [172, 16, 42, 1];
const MASK: [u8; 4] = [255, 255, 255, 0];

fn w(rel: &str, v: &str) -> std::io::Result<()> {
    fs::write(Path::new(G).join(rel), v)
        .map_err(|e| std::io::Error::new(e.kind(), format!("{rel}: {e}")))
}

/// The gadget's descriptors, strings and functions; binding it to a controller comes after.
fn configure(p: &taunus_device::Profile, net_fn: &str, net_inst: &str) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    let net_dir = format!("functions/{net_inst}");
    for d in ["strings/0x409", "configs/c.1/strings/0x409", "functions/acm.gs0", net_dir.as_str()] {
        fs::create_dir_all(Path::new(G).join(d)).map_err(|err| format!("{d}: {err}"))?;
    }
    w("idVendor", "0x1d6b").map_err(e)?; // Linux Foundation
    w("idProduct", "0x0104").map_err(e)?; // Multifunction Composite Gadget
    w("bcdUSB", "0x0200").map_err(e)?;
    w("bDeviceClass", "0xEF").map_err(e)?;
    w("bDeviceSubClass", "0x02").map_err(e)?;
    w("bDeviceProtocol", "0x01").map_err(e)?;
    let cmdline = fs::read_to_string("/proc/cmdline").unwrap_or_default();
    w("strings/0x409/serialnumber", &p.usb.serial(&cmdline).unwrap_or_else(|| p.id.clone()))
        .map_err(e)?;
    w("strings/0x409/manufacturer", &p.usb.manufacturer).map_err(e)?;
    w("strings/0x409/product", &p.usb.product).map_err(e)?;
    w("configs/c.1/strings/0x409/configuration", &format!("ACM+{}", net_fn.to_ascii_uppercase()))
        .map_err(e)?;
    w("configs/c.1/MaxPower", "250").map_err(e)?;
    for f in ["acm.gs0", net_inst] {
        let link = Path::new(G).join("configs/c.1").join(f);
        if fs::symlink_metadata(&link).is_err() {
            std::os::unix::fs::symlink(Path::new(G).join("functions").join(f), &link)
                .map_err(|err| format!("{f}: {err}"))?;
        }
    }
    Ok(())
}

/// The device controller to bind to; it may take a moment to appear.
fn first_udc() -> Option<String> {
    let mut udc = None;
    for _ in 0..50 {
        udc = fs::read_dir("/sys/class/udc").ok().and_then(|d| {
            let mut v: Vec<String> =
                d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v.into_iter().next()
        });
        if udc.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    udc
}

/// The network function's interface.
fn interface_name(net_inst: &str) -> String {
    fs::read_to_string(Path::new(G).join("functions").join(net_inst).join("ifname"))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty() && !s.contains('('))
        .unwrap_or_else(|| "usb0".into())
}

fn start() -> Result<(), String> {
    let p = taunus_system::profile(TAG);
    let cfs = Path::new("/sys/kernel/config");
    if !taunus_system::mountpoint(cfs) {
        taunus_system::mount(Some("none"), "/sys/kernel/config", Some("configfs"), 0, None)
            .map_err(|e| format!("configfs: {e}"))?;
    }
    if fs::read_to_string(Path::new(G).join("UDC")).is_ok_and(|u| !u.trim().is_empty()) {
        return Ok(()); // already up
    }
    let net_fn = p.usb.net_function.as_deref().unwrap_or("ncm");
    let net_inst = format!("{net_fn}.usb0");
    configure(p, net_fn, &net_inst)?;
    w("UDC", &first_udc().ok_or("no UDC")?).map_err(|e| e.to_string())?;
    if net_fn == "rndis" {
        // Samsung 4.14 f_rndis stalls TX if the interface is brought up before host enumeration
        std::thread::sleep(Duration::from_secs(1));
    }
    let ifc = interface_name(&net_inst);
    log_failure(TAG, "/run/taunus-usb.if", fs::write("/run/taunus-usb.if", format!("{ifc}\n")));
    net_up(&ifc).map_err(|err| format!("{ifc}: {err}"))
}

/// struct ifreq: the name, then a union (sockaddr / flags)
#[repr(C)]
struct IfReq {
    name: [u8; 16],
    data: [u8; 24],
}

fn ifreq(ifc: &str) -> IfReq {
    let mut r = IfReq { name: [0; 16], data: [0; 24] };
    let n = ifc.len().min(15);
    r.name[..n].copy_from_slice(&ifc.as_bytes()[..n]);
    r
}

fn sockaddr_in(r: &mut IfReq, a: [u8; 4]) {
    r.data = [0; 24];
    r.data[..2].copy_from_slice(&(libc::AF_INET as u16).to_ne_bytes());
    r.data[4..8].copy_from_slice(&a);
}

/// The address and netmask on the interface, and up (what `ip addr add` + `ip link set up` did).
fn net_up(ifc: &str) -> std::io::Result<()> {
    let s = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
    if s < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let s = unsafe { <std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(s) };
    let io = |req: libc::c_ulong, r: &mut IfReq| -> std::io::Result<()> {
        if unsafe { libc::ioctl(s.as_raw_fd(), req as _, r as *mut IfReq) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    };
    let mut r = ifreq(ifc);
    sockaddr_in(&mut r, ADDR);
    io(libc::SIOCSIFADDR, &mut r)?;
    sockaddr_in(&mut r, MASK);
    io(libc::SIOCSIFNETMASK, &mut r)?;
    let mut r = ifreq(ifc);
    io(libc::SIOCGIFFLAGS, &mut r)?;
    let flags = i16::from_ne_bytes([r.data[0], r.data[1]]) | libc::IFF_UP as i16;
    r.data[..2].copy_from_slice(&flags.to_ne_bytes());
    io(libc::SIOCSIFFLAGS, &mut r)
}

fn main() {
    match std::env::args().nth(1).as_deref().unwrap_or("start") {
        "start" => {
            if let Err(e) = start() {
                log(TAG, &e);
                std::process::exit(1)
            }
        }
        "stop" => {
            log_failure(TAG, "stop", w("UDC", "\n"));
        }
        _ => {
            eprintln!("usage: taunus-usb [start|stop]");
            std::process::exit(1)
        }
    }
}
