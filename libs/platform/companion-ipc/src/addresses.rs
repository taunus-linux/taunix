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

/// IPv4 first.
pub fn addresses() -> Vec<String> {
    let mut out: Vec<IpAddr> = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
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
        let ip = match unsafe { (*a.ifa_addr).sa_family } as i32 {
            libc::AF_INET => {
                let s = unsafe { *(a.ifa_addr as *const libc::sockaddr_in) };
                IpAddr::V4(Ipv4Addr::from(u32::from_be(s.sin_addr.s_addr)))
            }
            libc::AF_INET6 => {
                let s = unsafe { *(a.ifa_addr as *const libc::sockaddr_in6) };
                IpAddr::V6(Ipv6Addr::from(s.sin6_addr.s6_addr))
            }
            _ => continue,
        };
        if usable(ip) && !out.contains(&ip) {
            out.push(ip);
        }
    }
    unsafe { libc::freeifaddrs(list) };
    out.sort_by_key(|ip| ip.is_ipv6());
    out.truncate(4);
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
