//! The device's addresses on the home network.
use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Interfaces that are not the home network: loopback and the USB cable to a PC.
fn skip(name: &str) -> bool {
    name == "lo" || name.starts_with("usb")
}

fn usable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => !a.is_loopback() && !a.is_link_local(),
        // global and unique local; link local needs an interface name, which a phone cannot use
        IpAddr::V6(a) => !a.is_loopback() && (a.segments()[0] & 0xffc0) != 0xfe80,
    }
}

/// More are not told to a phone.
const MAX_ADDRESSES: usize = 4;

/// The IP address in an interface's socket address; `None` for other families.
///
/// # Safety
/// `addr` must point to a socket address as `getifaddrs` returns it.
unsafe fn ip_of(addr: *const libc::sockaddr) -> Option<IpAddr> {
    match unsafe { (*addr).sa_family } as i32 {
        libc::AF_INET => {
            let s = unsafe { *(addr as *const libc::sockaddr_in) };
            Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(s.sin_addr.s_addr))))
        }
        libc::AF_INET6 => {
            let s = unsafe { *(addr as *const libc::sockaddr_in6) };
            Some(IpAddr::V6(Ipv6Addr::from(s.sin6_addr.s6_addr)))
        }
        _ => None,
    }
}

/// The usable addresses of the interfaces that are up, IPv4 first, at most [`MAX_ADDRESSES`].
/// Empty (and logged) when the interfaces cannot be listed.
pub fn addresses() -> Vec<String> {
    let mut out: Vec<IpAddr> = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        let e = std::io::Error::last_os_error();
        eprintln!("companion-ipc: listing the interfaces: {e}");
        return Vec::new();
    }
    let mut at = list;
    while let Some(a) = unsafe { at.as_ref() } {
        at = a.ifa_next;
        let name = unsafe { CStr::from_ptr(a.ifa_name) }.to_string_lossy();
        let up = a.ifa_flags & libc::IFF_UP as u32 != 0;
        if a.ifa_addr.is_null() || !up || skip(&name) {
            continue;
        }
        let Some(ip) = (unsafe { ip_of(a.ifa_addr) }) else {
            continue;
        };
        if usable(ip) && !out.contains(&ip) {
            out.push(ip);
        }
    }
    unsafe { libc::freeifaddrs(list) };
    out.sort_by_key(|ip| ip.is_ipv6());
    out.truncate(MAX_ADDRESSES);
    out.iter().map(IpAddr::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_addresses() {
        assert!(usable("192.168.1.4".parse().unwrap()) && usable("fd00::1".parse().unwrap()));
        for a in ["127.0.0.1", "169.254.3.3", "fe80::1", "::1"] {
            assert!(!usable(a.parse().unwrap()), "{a}");
        }
        assert!(skip("usb0") && skip("lo") && !skip("wlan0"));
    }
}
