//! The daemon's listening socket, and telling the cable from programs on the device.
use std::io;
use std::net::TcpListener;
use std::os::fd::FromRawFd;

/// Is `ip` one of this device's own addresses (a connection from a program here, not over the
/// cable)?
pub(crate) fn local_address(ip: std::net::IpAddr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    let ip = match ip {
        std::net::IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => std::net::IpAddr::V4(v4),
            None => std::net::IpAddr::V6(v6),
        },
        v4 => v4,
    };
    let mut found = false;
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return true; // cannot tell: refuse
        }
        let mut p = list;
        while !p.is_null() {
            let a = (*p).ifa_addr;
            if !a.is_null() {
                let mine = match (*a).sa_family as i32 {
                    libc::AF_INET => {
                        let sin = &*(a as *const libc::sockaddr_in);
                        Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(
                            sin.sin_addr.s_addr,
                        ))))
                    }
                    libc::AF_INET6 => {
                        let sin6 = &*(a as *const libc::sockaddr_in6);
                        Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
                    }
                    _ => None,
                };
                found |= mine == Some(ip);
            }
            p = (*p).ifa_next;
        }
        libc::freeifaddrs(list);
    }
    found
}

/// Listen on `bind`, and with `iface` only for connections that come in through that interface.
pub(crate) fn listen(bind: &str, iface: Option<&str>) -> io::Result<TcpListener> {
    let Some(iface) = iface else { return TcpListener::bind(bind) };
    let addr: std::net::SocketAddrV4 = bind
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bind: an IPv4 address:port"))?;
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let l = TcpListener::from_raw_fd(fd);
        let one: libc::c_int = 1;
        let len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            &one as *const _ as *const libc::c_void,
            len,
        );
        if libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            iface.as_ptr() as *const libc::c_void,
            iface.len() as libc::socklen_t,
        ) != 0
        {
            return Err(io::Error::other(format!("{iface}: {}", io::Error::last_os_error())));
        }
        let sa = libc::sockaddr_in {
            sin_family: libc::AF_INET as libc::sa_family_t,
            sin_port: addr.port().to_be(),
            sin_addr: libc::in_addr { s_addr: u32::from(*addr.ip()).to_be() },
            sin_zero: [0; 8],
        };
        if libc::bind(
            fd,
            &sa as *const _ as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        if libc::listen(fd, 64) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    #[test]
    fn connections_from_the_device_itself_are_local() {
        assert!(local_address("127.0.0.1".parse().unwrap()));
        assert!(local_address("::1".parse().unwrap()));
        // TEST-NET: nobody's address
        assert!(!local_address("192.0.2.7".parse().unwrap()));
        // every address of this machine
        unsafe {
            let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
            assert_eq!(libc::getifaddrs(&mut list), 0);
            let mut p = list;
            while !p.is_null() {
                let a = (*p).ifa_addr;
                if !a.is_null() && (*a).sa_family as i32 == libc::AF_INET {
                    let sin = &*(a as *const libc::sockaddr_in);
                    let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    assert!(local_address(ip.into()), "{ip}");
                    assert!(local_address(ip.to_ipv6_mapped().into()), "{ip} mapped");
                }
                p = (*p).ifa_next;
            }
            libc::freeifaddrs(list);
        }
    }

    #[test]
    fn listen_on_one_interface() {
        let l = listen("127.0.0.1:0", Some("lo")).unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
        assert!(listen("127.0.0.1:0", Some("no-such-if0")).is_err());
    }
}
